//! Pure-Rust inline and display LaTeX math parser and native GPUI renderer.
//!
//! Provides a zero-external-dependency recursive-descent TeX math parser producing
//! [`MathNode`] trees, compact Unicode inline formatting (`$...$`), and centered
//! native GPUI box-tree rendering (`$$...$$` and ```` ```math ````) with real
//! stacked fractions, radical overbars, superscript/subscript offsets, and matrix
//! grids tagged with [`AriaRole::Math`].

use super::MarkdownTheme;
use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, apply_native_accessibility,
};
use gpui::prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled};
use gpui::{App, Div, ElementId, FontStyle, Rgba, SharedString, Stateful, div, px};

/// Delimiter style for a LaTeX matrix environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixKind {
    /// Unbracketed `\begin{matrix}` or `\begin{aligned}`.
    Plain,
    /// Parenthesized `\begin{pmatrix}` `( ... )`.
    Paren,
    /// Square-bracketed `\begin{bmatrix}` `[ ... ]`.
    Bracket,
    /// Curly-braced `\begin{Bmatrix}` `{ ... }`.
    Brace,
    /// Determinant bars `\begin{vmatrix}` `| ... |`.
    Pipe,
    /// Norm double-bars `\begin{Vmatrix}` `‖ ... ‖`.
    DoublePipe,
    /// Piecewise `\begin{cases}` `{ ...`.
    Cases,
}

impl MatrixKind {
    /// Opening and closing delimiter glyphs for this matrix kind.
    pub const fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Self::Plain => ("", ""),
            Self::Paren => ("(", ")"),
            Self::Bracket => ("[", "]"),
            Self::Brace => ("{", "}"),
            Self::Pipe => ("|", "|"),
            Self::DoublePipe => ("‖", "‖"),
            Self::Cases => ("{", ""),
        }
    }
}

/// Parsed LaTeX mathematical expression tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MathNode {
    /// Operator, Greek letter, relation, or punctuation symbol (`∑`, `α`, `+`, `≤`).
    Symbol(String),
    /// Upright text run (`\text{...}`, `\mathrm{...}`, `\sin`, `\lim`).
    Text(String),
    /// Numeric literal (`1`, `3.14`).
    Number(String),
    /// Mathematical variable identifier (`x`, `y`, `f`).
    Ident(String),
    /// Base expression with optional superscript and/or subscript.
    SupSub {
        /// Base atom.
        base: Box<MathNode>,
        /// Optional superscript (`^`).
        sup: Option<Box<MathNode>>,
        /// Optional subscript (`_`).
        sub: Option<Box<MathNode>>,
    },
    /// Stacked fraction (`\frac{num}{den}`).
    Frac {
        /// Numerator expression.
        num: Box<MathNode>,
        /// Denominator expression.
        den: Box<MathNode>,
    },
    /// Radical expression (`\sqrt{x}` or `\sqrt[n]{x}`).
    Sqrt {
        /// Optional root degree (`[n]`).
        degree: Option<Box<MathNode>>,
        /// Expression under the radical overbar.
        radicand: Box<MathNode>,
    },
    /// Stretchy delimited group (`\left( ... \right)`).
    Delimited {
        /// Left delimiter glyph (empty for `\left.`).
        left: String,
        /// Inner expression.
        inner: Box<MathNode>,
        /// Right delimiter glyph (empty for `\right.`).
        right: String,
    },
    /// 2D matrix or cases grid (`\begin{pmatrix} ... \end{pmatrix}`).
    Matrix {
        /// Bracket style around the grid.
        kind: MatrixKind,
        /// Row-major cells.
        rows: Vec<Vec<MathNode>>,
    },
    /// Horizontal sequence of math nodes.
    Row(Vec<MathNode>),
}

/// Parse a LaTeX math expression into a [`MathNode`] AST.
pub fn parse_math(latex: &str) -> MathNode {
    let mut parser = MathParser::new(latex);
    let nodes = parser.parse_sequence(StopToken::Eof);
    simplify_row(nodes)
}

/// Render inline LaTeX math (`$...$`) into a crisp Unicode mathematical string.
pub fn format_inline_math(latex: &str) -> String {
    let ast = parse_math(latex);
    let rendered = ast.to_inline_string();
    if rendered.is_empty() {
        latex.trim().to_string()
    } else {
        rendered
    }
}

impl MathNode {
    /// Format this AST node into compact inline Unicode notation.
    pub fn to_inline_string(&self) -> String {
        let mut out = String::new();
        write_inline(self, &mut out);
        out
    }

    fn is_atomic(&self) -> bool {
        matches!(
            self,
            Self::Symbol(_)
                | Self::Text(_)
                | Self::Number(_)
                | Self::Ident(_)
                | Self::Delimited { .. }
        )
    }

    fn is_big_operator(&self) -> bool {
        match self {
            Self::Symbol(s) => matches!(s.as_str(), "∑" | "∏" | "∐" | "∫" | "∬" | "∭" | "∮"),
            Self::Text(t) => matches!(t.as_str(), "lim" | "sup" | "inf" | "max" | "min"),
            _ => false,
        }
    }
}

fn simplify_row(mut nodes: Vec<MathNode>) -> MathNode {
    if nodes.len() == 1 {
        nodes.pop().unwrap_or_else(|| MathNode::Row(Vec::new()))
    } else {
        MathNode::Row(nodes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopToken<'a> {
    Eof,
    CloseBrace,
    CloseBracket,
    RightCommand,
    MatrixCellOrEnd(&'a str),
}

/// Nesting bound for untrusted LaTeX: every recursion path in this
/// parser re-enters `parse_sequence`, so capping its depth bounds the
/// call stack. Real formulas nest a handful of levels.
const MAX_MATH_DEPTH: usize = 64;

struct MathParser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> MathParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            depth: 0,
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else if ch == '%' {
                // LaTeX comment to end of line
                while let Some(c) = self.peek_char() {
                    self.pos += c.len_utf8();
                    if c == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn parse_sequence(&mut self, stop: StopToken<'_>) -> Vec<MathNode> {
        self.depth += 1;
        if self.depth > MAX_MATH_DEPTH {
            // Absurd nesting: truncate the rest of the formula
            // (display-only degradation) instead of overflowing.
            self.depth -= 1;
            self.pos = self.src.len();
            return Vec::new();
        }
        let items = self.parse_sequence_inner(stop);
        self.depth -= 1;
        items
    }

    fn parse_sequence_inner(&mut self, stop: StopToken<'_>) -> Vec<MathNode> {
        let mut items = Vec::new();
        loop {
            self.skip_whitespace();
            if self.pos >= self.src.len() {
                break;
            }
            match stop {
                StopToken::Eof => {}
                StopToken::CloseBrace if self.peek_char() == Some('}') => break,
                StopToken::CloseBracket if self.peek_char() == Some(']') => break,
                StopToken::RightCommand if self.starts_with_command("right") => break,
                StopToken::MatrixCellOrEnd(env) => {
                    if self.peek_char() == Some('&')
                        || self.rest().starts_with(r"\\")
                        || self.starts_with_end(env)
                    {
                        break;
                    }
                }
                StopToken::CloseBrace | StopToken::CloseBracket | StopToken::RightCommand => {}
            }

            // Unmatched `}` at top level should advance safely instead of looping forever.
            if self.peek_char() == Some('}') && stop != StopToken::CloseBrace {
                self.pos += 1;
                continue;
            }

            let Some(atom) = self.parse_atom_with_scripts() else {
                break;
            };
            items.push(atom);
        }
        items
    }

    fn starts_with_command(&self, cmd: &str) -> bool {
        let rest = self.rest();
        if let Some(after_slash) = rest.strip_prefix('\\')
            && let Some(tail) = after_slash.strip_prefix(cmd)
        {
            return tail.chars().next().is_none_or(|c| !c.is_ascii_alphabetic());
        }
        false
    }

    fn starts_with_end(&self, env: &str) -> bool {
        let rest = self.rest();
        let Some(after_end) = rest.strip_prefix(r"\end") else {
            return false;
        };
        let after_ws = after_end.trim_start();
        let Some(inside) = after_ws.strip_prefix('{') else {
            return false;
        };
        inside
            .strip_prefix(env)
            .is_some_and(|t| t.trim_start().starts_with('}'))
    }

    fn consume_end(&mut self, env: &str) {
        if self.starts_with_end(env) {
            self.pos += r"\end".len();
            self.skip_whitespace();
            if self.peek_char() == Some('{') {
                self.pos += 1;
                while let Some(c) = self.peek_char() {
                    self.pos += c.len_utf8();
                    if c == '}' {
                        break;
                    }
                }
            }
        }
    }

    fn parse_atom_with_scripts(&mut self) -> Option<MathNode> {
        let base = self.parse_primary()?;
        let mut sup: Option<Box<MathNode>> = None;
        let mut sub: Option<Box<MathNode>> = None;

        loop {
            self.skip_whitespace();
            match self.peek_char() {
                Some('^') if sup.is_none() => {
                    self.pos += 1;
                    if let Some(arg) = self.parse_script_arg() {
                        sup = Some(Box::new(arg));
                    }
                }
                Some('_') if sub.is_none() => {
                    self.pos += 1;
                    if let Some(arg) = self.parse_script_arg() {
                        sub = Some(Box::new(arg));
                    }
                }
                Some('\'') => {
                    let mut primes = String::new();
                    while self.peek_char() == Some('\'') {
                        self.pos += 1;
                        primes.push('′');
                    }
                    let prime_node = MathNode::Symbol(primes);
                    sup = Some(Box::new(match sup.take() {
                        Some(existing) => MathNode::Row(vec![*existing, prime_node]),
                        None => prime_node,
                    }));
                }
                _ => break,
            }
        }

        if sup.is_some() || sub.is_some() {
            Some(MathNode::SupSub {
                base: Box::new(base),
                sup,
                sub,
            })
        } else {
            Some(base)
        }
    }

    fn parse_script_arg(&mut self) -> Option<MathNode> {
        self.skip_whitespace();
        self.parse_primary()
    }

    fn parse_group_arg(&mut self) -> MathNode {
        self.skip_whitespace();
        if self.peek_char() == Some('{') {
            self.pos += 1;
            let seq = self.parse_sequence(StopToken::CloseBrace);
            if self.peek_char() == Some('}') {
                self.pos += 1;
            }
            simplify_row(seq)
        } else {
            self.parse_primary()
                .unwrap_or_else(|| MathNode::Row(Vec::new()))
        }
    }

    fn parse_raw_braced_text(&mut self) -> String {
        self.skip_whitespace();
        if self.peek_char() != Some('{') {
            return self.peek_char().map_or_default(|c| {
                self.pos += c.len_utf8();
                c.to_string()
            });
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        while let Some(ch) = self.peek_char() {
            if ch == '{' {
                depth += 1;
                self.pos += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    let text = self.src[start..self.pos].to_string();
                    self.pos += 1;
                    return text;
                }
                self.pos += 1;
            } else {
                self.pos += ch.len_utf8();
            }
        }
        self.src[start..].to_string()
    }

    fn parse_primary(&mut self) -> Option<MathNode> {
        self.skip_whitespace();
        let ch = self.peek_char()?;

        if ch == '{' {
            self.pos += 1;
            let seq = self.parse_sequence(StopToken::CloseBrace);
            if self.peek_char() == Some('}') {
                self.pos += 1;
            }
            return Some(simplify_row(seq));
        }

        if ch == '\\' {
            return Some(self.parse_command());
        }

        if ch.is_ascii_digit() {
            let start = self.pos;
            while let Some(c) = self.peek_char() {
                if c.is_ascii_digit()
                    || (c == '.'
                        && self.src[self.pos + 1..]
                            .chars()
                            .next()
                            .is_some_and(|n| n.is_ascii_digit()))
                {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return Some(MathNode::Number(self.src[start..self.pos].to_string()));
        }

        if ch.is_ascii_alphabetic() {
            self.pos += 1;
            return Some(MathNode::Ident(ch.to_string()));
        }

        self.pos += ch.len_utf8();
        let mapped = match ch {
            '-' => "−".to_string(),
            '*' => "∗".to_string(),
            _ => ch.to_string(),
        };
        Some(MathNode::Symbol(mapped))
    }

    fn parse_command(&mut self) -> MathNode {
        self.pos += 1; // skip '\'
        let Some(first) = self.peek_char() else {
            return MathNode::Symbol(String::new());
        };

        if !first.is_ascii_alphabetic() {
            self.pos += first.len_utf8();
            return match first {
                '{' => MathNode::Symbol("{".into()),
                '}' => MathNode::Symbol("}".into()),
                '%' => MathNode::Symbol("%".into()),
                '_' => MathNode::Symbol("_".into()),
                '&' => MathNode::Symbol("&".into()),
                '#' => MathNode::Symbol("#".into()),
                '$' => MathNode::Symbol("$".into()),
                '|' => MathNode::Symbol("‖".into()),
                ',' => MathNode::Text("\u{2009}".into()),
                ';' | ':' | ' ' => MathNode::Text(" ".into()),
                '!' => MathNode::Row(Vec::new()),
                '\\' => MathNode::Symbol("\n".into()),
                _ => MathNode::Symbol(first.to_string()),
            };
        }

        let start = self.pos;
        while let Some(c) = self.peek_char() {
            if c.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let cmd = &self.src[start..self.pos];

        match cmd {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.parse_group_arg();
                let den = self.parse_group_arg();
                MathNode::Frac {
                    num: Box::new(num),
                    den: Box::new(den),
                }
            }
            "sqrt" => {
                self.skip_whitespace();
                let degree = (self.peek_char() == Some('[')).then(|| {
                    self.pos += 1;
                    let deg = self.parse_sequence(StopToken::CloseBracket);
                    if self.peek_char() == Some(']') {
                        self.pos += 1;
                    }
                    Box::new(simplify_row(deg))
                });
                let radicand = self.parse_group_arg();
                MathNode::Sqrt {
                    degree,
                    radicand: Box::new(radicand),
                }
            }
            "left" => {
                let left = self.parse_delimiter();
                let inner = simplify_row(self.parse_sequence(StopToken::RightCommand));
                let right = if self.starts_with_command("right") {
                    self.pos += r"\right".len();
                    self.parse_delimiter()
                } else {
                    String::new()
                };
                MathNode::Delimited {
                    left,
                    inner: Box::new(inner),
                    right,
                }
            }
            "begin" => {
                let env = self.parse_raw_braced_text();
                self.parse_environment(env.trim())
            }
            "mathbb" => {
                let raw = self.parse_raw_braced_text();
                MathNode::Symbol(raw.chars().map(map_mathbb).collect())
            }
            "mathcal" => {
                let raw = self.parse_raw_braced_text();
                MathNode::Symbol(raw.chars().map(map_mathcal).collect())
            }
            "text" | "textrm" | "mathrm" | "operatorname" | "mathbf" | "textbf" | "mathit"
            | "mathsf" | "mathtt" => {
                let raw = self.parse_raw_braced_text();
                MathNode::Text(raw)
            }
            "hat" | "widehat" => self.parse_accent('\u{0302}'),
            "bar" | "overline" => self.parse_accent('\u{0304}'),
            "vec" | "overrightarrow" => self.parse_accent('\u{20D7}'),
            "dot" => self.parse_accent('\u{0307}'),
            "ddot" => self.parse_accent('\u{0308}'),
            "tilde" | "widetilde" => self.parse_accent('\u{0303}'),
            "quad" => MathNode::Text("  ".into()),
            "qquad" => MathNode::Text("    ".into()),
            "displaystyle" | "textstyle" | "scriptstyle" | "limits" | "nolimits" => {
                MathNode::Row(Vec::new())
            }
            _ => {
                if let Some(op) = lookup_named_operator(cmd) {
                    MathNode::Text(op.to_string())
                } else if let Some(sym) = lookup_symbol(cmd) {
                    MathNode::Symbol(sym.to_string())
                } else {
                    MathNode::Text(format!(r"\{cmd}"))
                }
            }
        }
    }

    fn parse_accent(&mut self, combining: char) -> MathNode {
        let target = self.parse_group_arg();
        let mut s = target.to_inline_string();
        if s.is_empty() {
            s.push('◌');
        }
        s.push(combining);
        MathNode::Ident(s)
    }

    fn parse_delimiter(&mut self) -> String {
        self.skip_whitespace();
        let Some(ch) = self.peek_char() else {
            return String::new();
        };
        if ch == '.' {
            self.pos += 1;
            return String::new();
        }
        if ch == '\\' {
            self.pos += 1;
            let Some(next) = self.peek_char() else {
                return String::new();
            };
            if !next.is_ascii_alphabetic() {
                self.pos += next.len_utf8();
                return match next {
                    '{' => "{".into(),
                    '}' => "}".into(),
                    '|' => "‖".into(),
                    _ => next.to_string(),
                };
            }
            let start = self.pos;
            while let Some(c) = self.peek_char() {
                if c.is_ascii_alphabetic() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let name = &self.src[start..self.pos];
            return match name {
                "langle" => "⟨".into(),
                "rangle" => "⟩".into(),
                "lfloor" => "⌊".into(),
                "rfloor" => "⌋".into(),
                "lceil" => "⌈".into(),
                "rceil" => "⌉".into(),
                "vert" => "|".into(),
                "Vert" => "‖".into(),
                _ => lookup_symbol(name).unwrap_or("").to_string(),
            };
        }
        self.pos += ch.len_utf8();
        ch.to_string()
    }

    fn parse_environment(&mut self, env: &str) -> MathNode {
        let kind = match env {
            "pmatrix" => MatrixKind::Paren,
            "bmatrix" => MatrixKind::Bracket,
            "Bmatrix" => MatrixKind::Brace,
            "vmatrix" => MatrixKind::Pipe,
            "Vmatrix" => MatrixKind::DoublePipe,
            "cases" => MatrixKind::Cases,
            _ => MatrixKind::Plain,
        };

        let mut rows: Vec<Vec<MathNode>> = Vec::new();
        let mut current_row: Vec<MathNode> = Vec::new();

        loop {
            let cell = simplify_row(self.parse_sequence(StopToken::MatrixCellOrEnd(env)));
            current_row.push(cell);

            self.skip_whitespace();
            if self.pos >= self.src.len() {
                rows.push(current_row);
                break;
            }
            if self.starts_with_end(env) {
                self.consume_end(env);
                if !(current_row.len() == 1
                    && matches!(&current_row[0], MathNode::Row(v) if v.is_empty())
                    && !rows.is_empty())
                {
                    rows.push(current_row);
                }
                break;
            }
            if self.peek_char() == Some('&') {
                self.pos += 1;
            } else if self.rest().starts_with(r"\\") {
                self.pos += 2;
                // Optional row spacing `\\[4pt]`
                self.skip_whitespace();
                if self.peek_char() == Some('[') {
                    self.pos += 1;
                    while let Some(c) = self.peek_char() {
                        self.pos += c.len_utf8();
                        if c == ']' {
                            break;
                        }
                    }
                }
                rows.push(current_row);
                current_row = Vec::new();
            } else {
                rows.push(current_row);
                break;
            }
        }

        MathNode::Matrix { kind, rows }
    }
}

fn lookup_named_operator(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "cot" => "cot",
        "sec" => "sec",
        "csc" => "csc",
        "arcsin" => "arcsin",
        "arccos" => "arccos",
        "arctan" => "arctan",
        "sinh" => "sinh",
        "cosh" => "cosh",
        "tanh" => "tanh",
        "log" => "log",
        "ln" => "ln",
        "lg" => "lg",
        "exp" => "exp",
        "lim" => "lim",
        "limsup" => "lim sup",
        "liminf" => "lim inf",
        "sup" => "sup",
        "inf" => "inf",
        "min" => "min",
        "max" => "max",
        "arg" => "arg",
        "argmin" => "arg min",
        "argmax" => "arg max",
        "det" => "det",
        "dim" => "dim",
        "deg" => "deg",
        "gcd" => "gcd",
        "hom" => "hom",
        "ker" => "ker",
        "Pr" => "Pr",
        "mod" | "bmod" => "mod",
        _ => return None,
    })
}

/// Look up a LaTeX symbol command (`\alpha` -> `"α"`).
pub fn lookup_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        // Lowercase Greek
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ϵ",
        "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "vartheta" => "ϑ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "varpi" => "ϖ",
        "rho" => "ρ",
        "varrho" => "ϱ",
        "sigma" => "σ",
        "varsigma" => "ς",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "ϕ",
        "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        // Uppercase Greek
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        // Big operators & calculus
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "partial" => "∂",
        "nabla" => "∇",
        "infty" => "∞",
        "aleph" => "ℵ",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "emptyset" | "varnothing" => "∅",
        "wp" => "℘",
        // Binary operators
        "pm" => "±",
        "mp" => "∓",
        "times" => "×",
        "cdot" => "·",
        "cdots" => "⋯",
        "ldots" | "dots" => "…",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "div" => "÷",
        "ast" => "∗",
        "star" => "⋆",
        "circ" => "∘",
        "bullet" => "•",
        "oplus" => "⊕",
        "ominus" => "⊖",
        "otimes" => "⊗",
        "oslash" => "⊘",
        "odot" => "⊙",
        "dagger" => "†",
        "ddagger" => "‡",
        // Relations
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "ll" => "≪",
        "gg" => "≫",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "perp" => "⊥",
        "parallel" => "∥",
        "mid" => "∣",
        // Set & logic
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "supset" => "⊃",
        "subseteq" => "⊆",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "setminus" => "∖",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "vdash" => "⊢",
        "models" => "⊨",
        "top" => "⊤",
        "bot" => "⊥",
        "therefore" => "∴",
        "because" => "∵",
        // Arrows
        "rightarrow" | "to" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "updownarrow" => "↕",
        "Uparrow" => "⇑",
        "Downarrow" => "⇓",
        "nearrow" => "↗",
        "searrow" => "↘",
        "swarrow" => "SW",
        "nwarrow" => "↖",
        "hookrightarrow" => "↪",
        "longrightarrow" => "⟶",
        "Longrightarrow" => "⟹",
        // Delimiters
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "vert" => "|",
        "Vert" => "‖",
        "degree" => "°",
        "prime" => "′",
        _ => return None,
    })
}

fn map_mathbb(ch: char) -> char {
    match ch {
        'A' => '𝔸',
        'B' => '𝔹',
        'C' => 'ℂ',
        'D' => '𝔻',
        'E' => '𝔼',
        'F' => '𝔽',
        'G' => '𝔾',
        'H' => 'ℍ',
        'I' => '𝕀',
        'J' => '𝕁',
        'K' => '𝕂',
        'L' => '𝕃',
        'M' => '𝕄',
        'N' => 'ℕ',
        'O' => '𝕆',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'S' => '𝕊',
        'T' => '𝕋',
        'U' => '𝕌',
        'V' => '𝕍',
        'W' => '𝕎',
        'X' => '𝕏',
        'Y' => '𝕐',
        'Z' => 'ℤ',
        '1' => '𝟙',
        _ => ch,
    }
}

fn map_mathcal(ch: char) -> char {
    match ch {
        'A' => '𝒜',
        'B' => 'ℬ',
        'C' => '𝒞',
        'D' => '𝒟',
        'E' => 'ℰ',
        'F' => 'ℱ',
        'G' => '𝒢',
        'H' => 'ℋ',
        'I' => 'ℐ',
        'J' => '𝒥',
        'K' => '𝒦',
        'L' => 'ℒ',
        'M' => 'ℳ',
        'N' => '𝒩',
        'O' => '𝒪',
        'P' => '𝒫',
        'Q' => '𝒬',
        'R' => 'ℛ',
        'S' => '𝒮',
        'T' => '𝒯',
        'U' => '𝒰',
        'V' => '𝒱',
        'W' => '𝒲',
        'X' => '𝒳',
        'Y' => '𝒴',
        'Z' => '𝒵',
        _ => ch,
    }
}

fn try_unicode_superscript(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch == ' ' {
            continue;
        }
        let mapped = match ch {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            '+' => '⁺',
            '-' | '−' => '⁻',
            '=' => '⁼',
            '(' => '⁽',
            ')' => '⁾',
            'n' => 'ⁿ',
            'i' => 'ⁱ',
            'T' => 'ᵀ',
            _ => return None,
        };
        out.push(mapped);
    }
    (!out.is_empty()).then_some(out)
}

fn try_unicode_subscript(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch == ' ' {
            continue;
        }
        let mapped = match ch {
            '0' => '₀',
            '1' => '₁',
            '2' => '₂',
            '3' => '₃',
            '4' => '₄',
            '5' => '₅',
            '6' => '₆',
            '7' => '₇',
            '8' => '₈',
            '9' => '₉',
            '+' => '₊',
            '-' | '−' => '₋',
            '=' => '₌',
            '(' => '₍',
            ')' => '₎',
            'a' => 'ₐ',
            'e' => 'ₑ',
            'h' => 'ₕ',
            'i' => 'ᵢ',
            'j' => 'ⱼ',
            'k' => 'ₖ',
            'l' => 'ₗ',
            'm' => 'ₘ',
            'n' => 'ₙ',
            'o' => 'ₒ',
            'p' => 'ₚ',
            'r' => 'ᵣ',
            's' => 'ₛ',
            't' => 'ₜ',
            'u' => 'ᵤ',
            'v' => 'ᵥ',
            'x' => 'ₓ',
            _ => return None,
        };
        out.push(mapped);
    }
    (!out.is_empty()).then_some(out)
}

fn is_spaced_operator(sym: &str) -> bool {
    matches!(
        sym,
        "+" | "−"
            | "="
            | "±"
            | "∓"
            | "×"
            | "÷"
            | "≤"
            | "≥"
            | "≪"
            | "≫"
            | "≠"
            | "≈"
            | "≡"
            | "∼"
            | "≃"
            | "≅"
            | "∝"
            | "∈"
            | "∉"
            | "⊂"
            | "⊃"
            | "⊆"
            | "⊇"
            | "∪"
            | "∩"
            | "→"
            | "←"
            | "↔"
            | "⇒"
            | "⇐"
            | "⇔"
            | "↦"
            | "∧"
            | "∨"
    )
}

fn write_inline(node: &MathNode, out: &mut String) {
    match node {
        MathNode::Symbol(s) => {
            if is_spaced_operator(s)
                && !out.is_empty()
                && !out.ends_with(' ')
                && !out.ends_with('(')
            {
                out.push(' ');
                out.push_str(s);
                out.push(' ');
            } else {
                out.push_str(s);
            }
        }
        MathNode::Text(t) | MathNode::Number(t) | MathNode::Ident(t) => out.push_str(t),
        MathNode::SupSub { base, sup, sub } => {
            write_inline(base, out);
            if let Some(sub_node) = sub {
                let sub_str = sub_node.to_inline_string();
                if let Some(uni) = try_unicode_subscript(sub_str.trim()) {
                    out.push_str(&uni);
                } else {
                    out.push_str("_(");
                    out.push_str(sub_str.trim());
                    out.push(')');
                }
            }
            if let Some(sup_node) = sup {
                let sup_str = sup_node.to_inline_string();
                if let Some(uni) = try_unicode_superscript(sup_str.trim()) {
                    out.push_str(&uni);
                } else {
                    out.push_str("^(");
                    out.push_str(sup_str.trim());
                    out.push(')');
                }
            }
        }
        MathNode::Frac { num, den } => {
            if num.is_atomic() {
                write_inline(num, out);
            } else {
                out.push('(');
                write_inline(num, out);
                out.push(')');
            }
            out.push('⁄');
            if den.is_atomic() {
                write_inline(den, out);
            } else {
                out.push('(');
                write_inline(den, out);
                out.push(')');
            }
        }
        MathNode::Sqrt { degree, radicand } => {
            let root = match degree.as_deref() {
                Some(MathNode::Number(n)) if n == "3" => "∛",
                Some(MathNode::Number(n)) if n == "4" => "∜",
                Some(deg) => {
                    let ds = deg.to_inline_string();
                    if let Some(uni) = try_unicode_superscript(ds.trim()) {
                        out.push_str(&uni);
                    }
                    "√"
                }
                None => "√",
            };
            out.push_str(root);
            if radicand.is_atomic() {
                write_inline(radicand, out);
            } else {
                out.push('(');
                write_inline(radicand, out);
                out.push(')');
            }
        }
        MathNode::Delimited { left, inner, right } => {
            out.push_str(left);
            write_inline(inner, out);
            out.push_str(right);
        }
        MathNode::Matrix { kind, rows } => {
            let (l, r) = kind.delimiters();
            out.push_str(if l.is_empty() { "[" } else { l });
            for (r_idx, row) in rows.iter().enumerate() {
                if r_idx > 0 {
                    out.push_str("; ");
                }
                for (c_idx, cell) in row.iter().enumerate() {
                    if c_idx > 0 {
                        out.push_str(", ");
                    }
                    write_inline(cell, out);
                }
            }
            out.push_str(if r.is_empty() { "]" } else { r });
        }
        MathNode::Row(items) => {
            for item in items {
                write_inline(item, out);
            }
        }
    }
}

/// Render a display-math expression (`$$...$$` or ```` ```math ````) into a native GPUI tree
/// with [`AriaRole::Math`] and the raw LaTeX accessible label.
pub fn render_display_math(
    id: ElementId,
    latex: &SharedString,
    ast: &MathNode,
    theme: &MarkdownTheme,
    cx: &mut App,
) -> Stateful<Div> {
    let props = AriaProps::with_role(AriaRole::Math);
    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: latex.clone(),
        props: props.clone(),
    });

    let color = theme.heading;
    let container = div()
        .id(id)
        .w_full()
        .py_2()
        .px_3()
        .rounded(px(6.0))
        .bg(theme.code_background)
        .overflow_x_scroll()
        .flex()
        .justify_center()
        .items_center()
        .text_color(color)
        .child(render_math_node(ast, color, false));

    apply_native_accessibility(container, latex.clone(), &props)
}

/// Render a [`MathNode`] into a GPUI [`Div`] layout box tree.
pub fn render_math_node(node: &MathNode, color: Rgba, compact: bool) -> Div {
    match node {
        MathNode::Symbol(s) => {
            let mut el = div().flex().items_center().child(s.clone());
            if is_spaced_operator(s) && !compact {
                el = el.px_1();
            }
            el
        }
        MathNode::Text(t) => div().flex().items_center().px_0p5().child(t.clone()),
        MathNode::Number(n) => div().flex().items_center().child(n.clone()),
        MathNode::Ident(id) => {
            let mut style_div = div().flex().items_center();
            style_div.style().text.font_style = Some(FontStyle::Italic);
            style_div.child(id.clone())
        }
        MathNode::SupSub { base, sup, sub } => {
            if !compact && base.is_big_operator() {
                let mut col = div().flex().flex_col().items_center().px_1();
                if let Some(sup_node) = sup {
                    col = col.child(
                        div()
                            .text_xs()
                            .child(render_math_node(sup_node, color, true)),
                    );
                }
                col = col.child(div().text_lg().child(render_math_node(base, color, false)));
                if let Some(sub_node) = sub {
                    col = col.child(
                        div()
                            .text_xs()
                            .child(render_math_node(sub_node, color, true)),
                    );
                }
                return col;
            }

            let mut scripts = div().flex().flex_col().justify_between().ml_0p5();
            if let Some(sup_node) = sup {
                scripts = scripts.child(
                    div()
                        .text_xs()
                        .mb_1()
                        .child(render_math_node(sup_node, color, true)),
                );
            }
            if let Some(sub_node) = sub {
                scripts = scripts.child(
                    div()
                        .text_xs()
                        .mt_1()
                        .child(render_math_node(sub_node, color, true)),
                );
            }
            div()
                .flex()
                .items_center()
                .child(render_math_node(base, color, compact))
                .child(scripts)
        }
        MathNode::Frac { num, den } => div()
            .flex()
            .flex_col()
            .items_center()
            .px_1()
            .child(
                div()
                    .px_1()
                    .pb_0p5()
                    .child(render_math_node(num, color, true)),
            )
            .child(div().w_full().min_w(px(12.0)).h(px(1.0)).bg(color))
            .child(
                div()
                    .px_1()
                    .pt_0p5()
                    .child(render_math_node(den, color, true)),
            ),
        MathNode::Sqrt { degree, radicand } => {
            let mut row = div().flex().items_end().px_0p5();
            if let Some(deg) = degree {
                row = row.child(
                    div()
                        .text_xs()
                        .mb_2()
                        .mr(px(-2.0))
                        .child(render_math_node(deg, color, true)),
                );
            }
            row.child(div().mr(px(1.0)).child("√")).child(
                div()
                    .border_t_1()
                    .border_color(color)
                    .px_1()
                    .pt_0p5()
                    .child(render_math_node(radicand, color, compact)),
            )
        }
        MathNode::Delimited { left, inner, right } => {
            let mut row = div().flex().items_center();
            if !left.is_empty() {
                row = row.child(div().px_0p5().text_lg().child(left.clone()));
            }
            row = row.child(render_math_node(inner, color, compact));
            if !right.is_empty() {
                row = row.child(div().px_0p5().text_lg().child(right.clone()));
            }
            row
        }
        MathNode::Matrix { kind, rows } => {
            let (left, right) = kind.delimiters();
            let mut grid = div().flex().flex_col().gap_1().px_1();
            for r in rows {
                let mut row_el = div().flex().items_center().gap_3();
                for cell in r {
                    row_el = row_el.child(
                        div()
                            .min_w(px(18.0))
                            .flex()
                            .justify_center()
                            .child(render_math_node(cell, color, true)),
                    );
                }
                grid = grid.child(row_el);
            }
            let mut wrapper = div().flex().items_center().px_1();
            if !left.is_empty() {
                wrapper = wrapper.child(div().text_xl().px_0p5().child(left));
            }
            wrapper = wrapper.child(grid);
            if !right.is_empty() {
                wrapper = wrapper.child(div().text_xl().px_0p5().child(right));
            }
            wrapper
        }
        MathNode::Row(items) => {
            let mut row = div().flex().items_center();
            for item in items {
                row = row.child(render_math_node(item, color, compact));
            }
            row
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_MATH_DEPTH, MathNode, format_inline_math, parse_math};

    #[test]
    fn absurd_nesting_truncates_instead_of_overflowing() {
        // Brace nesting far past the depth cap must return (truncated)
        // instead of overflowing the parser recursion.
        let deep = format!("{}x{}", "{".repeat(5_000), "}".repeat(5_000));
        let _ = parse_math(&deep);
        let _ = format_inline_math(&deep);

        let nested_frac = format!("{}{}", r"\frac{".repeat(500), "}".repeat(1_000));
        let _ = parse_math(&nested_frac);

        let nested_script = format!("x{}", "^{".repeat(500));
        let _ = parse_math(&nested_script);
    }

    #[test]
    fn ordinary_formulas_still_parse() {
        assert!(matches!(
            parse_math(r"\frac{a}{b} + x^{2}"),
            MathNode::Row(_)
        ));
        assert_eq!(format_inline_math("x + 1"), "x + 1");
    }

    #[test]
    fn nesting_at_depth_cap_parses_one_more_truncates() {
        // The entry sequence is depth 1 and each brace group adds one
        // frame: MAX_MATH_DEPTH - 1 braces peak exactly at the cap and
        // keep the payload; one more brace truncates it away.
        let at_cap = format!(
            "{}x{}",
            "{".repeat(MAX_MATH_DEPTH - 1),
            "}".repeat(MAX_MATH_DEPTH - 1)
        );
        assert!(
            parse_math(&at_cap).to_inline_string().contains('x'),
            "nesting at the cap must keep its payload"
        );

        let past_cap = format!(
            "{}x{}",
            "{".repeat(MAX_MATH_DEPTH),
            "}".repeat(MAX_MATH_DEPTH)
        );
        assert!(
            !parse_math(&past_cap).to_inline_string().contains('x'),
            "nesting past the cap must truncate the payload"
        );
    }
}
