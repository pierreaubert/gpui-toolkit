//! Lightweight zero-C-dependency line-state syntax highlighter.
//!
//! Provides incremental per-line tokenization (`(SyntaxLanguage, LineState, &str) -> (LineState, Vec<SyntaxSpan>)`)
//! shared by [`crate::text_editor`] and [`crate::markdown`] fenced code blocks.
//! Each line carries only a 2-byte [`LineState`], allowing $O(1)$ per-line state storage
//! and fast incremental re-lexing from an edit line until [`LineState`] converges.

use crate::ComponentTheme;
use gpui::{FontStyle, FontWeight, HighlightStyle, Rgba, rgba};
use std::ops::Range;

/// Supported syntax-highlighting languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SyntaxLanguage {
    /// Unhighlighted plain text.
    #[default]
    PlainText,
    /// Rust source code.
    Rust,
    /// Python source code.
    Python,
    /// JavaScript / JSX source code.
    JavaScript,
    /// TypeScript / TSX source code.
    TypeScript,
    /// JSON / JSONC data.
    Json,
    /// TOML configuration.
    Toml,
    /// Markdown prose and embedded code fences.
    Markdown,
    /// WebGPU Shading Language (WGSL) / GLSL shaders.
    Wgsl,
    /// C / C++ source and headers.
    Cpp,
    /// POSIX shell / Bash / Zsh scripts.
    Shell,
    /// HTML / XML / SVG markup.
    Html,
    /// CSS / SCSS stylesheets.
    Css,
    /// SQL queries.
    Sql,
    /// YAML configuration.
    Yaml,
}

impl SyntaxLanguage {
    /// Resolve a language from a Markdown code-fence info string (e.g. `"rust,no_run"`).
    pub fn from_fence(info: &str) -> Self {
        let token = info
            .trim()
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | ':' | ';'))
            .next()
            .unwrap_or("")
            .trim();
        Self::from_id_or_ext(token)
    }

    /// Resolve a language from a file extension or language identifier.
    pub fn from_extension(ext: &str) -> Self {
        Self::from_id_or_ext(ext.trim().trim_start_matches('.'))
    }

    fn from_id_or_ext(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "rs" | "rust" => Self::Rust,
            "py" | "python" | "pyi" | "star" => Self::Python,
            "js" | "jsx" | "mjs" | "cjs" | "javascript" => Self::JavaScript,
            "ts" | "tsx" | "mts" | "cts" | "typescript" => Self::TypeScript,
            "json" | "jsonc" | "jsonl" => Self::Json,
            "toml" => Self::Toml,
            "md" | "markdown" | "mdx" => Self::Markdown,
            "wgsl" | "glsl" | "hlsl" | "vert" | "frag" | "comp" => Self::Wgsl,
            "c" | "cc" | "cpp" | "cxx" | "c++" | "h" | "hh" | "hpp" | "hxx" | "objc" => Self::Cpp,
            "sh" | "bash" | "zsh" | "fish" | "shell" | "console" => Self::Shell,
            "html" | "htm" | "xml" | "svg" | "xhtml" => Self::Html,
            "css" | "scss" | "less" => Self::Css,
            "sql" | "sqlite" | "postgres" | "postgresql" => Self::Sql,
            "yaml" | "yml" => Self::Yaml,
            _ => Self::PlainText,
        }
    }

    /// Human-readable display label for code headers and status bars.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::PlainText => "Plain Text",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Markdown => "Markdown",
            Self::Wgsl => "WGSL",
            Self::Cpp => "C/C++",
            Self::Shell => "Shell",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Sql => "SQL",
            Self::Yaml => "YAML",
        }
    }

    /// Canonical lowercase identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::PlainText => "text",
            Self::Rust => "rust",
            Self::Python => "python",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
            Self::Wgsl => "wgsl",
            Self::Cpp => "cpp",
            Self::Shell => "shell",
            Self::Html => "html",
            Self::Css => "css",
            Self::Sql => "sql",
            Self::Yaml => "yaml",
        }
    }

    /// Single-line comment prefix used for toggle-comment commands, if supported.
    pub const fn line_comment_prefix(self) -> Option<&'static str> {
        match self {
            Self::Rust | Self::JavaScript | Self::TypeScript | Self::Wgsl | Self::Cpp => Some("//"),
            Self::Python | Self::Toml | Self::Shell | Self::Yaml => Some("#"),
            Self::Sql => Some("--"),
            Self::PlainText | Self::Json | Self::Markdown | Self::Html | Self::Css => None,
        }
    }

    const fn to_code(self) -> u16 {
        match self {
            Self::PlainText => 0,
            Self::Rust => 1,
            Self::Python => 2,
            Self::JavaScript => 3,
            Self::TypeScript => 4,
            Self::Json => 5,
            Self::Toml => 6,
            Self::Markdown => 7,
            Self::Wgsl => 8,
            Self::Cpp => 9,
            Self::Shell => 10,
            Self::Html => 11,
            Self::Css => 12,
            Self::Sql => 13,
            Self::Yaml => 14,
        }
    }

    const fn from_code(code: u16) -> Self {
        match code {
            1 => Self::Rust,
            2 => Self::Python,
            3 => Self::JavaScript,
            4 => Self::TypeScript,
            5 => Self::Json,
            6 => Self::Toml,
            7 => Self::Markdown,
            8 => Self::Wgsl,
            9 => Self::Cpp,
            10 => Self::Shell,
            11 => Self::Html,
            12 => Self::Css,
            13 => Self::Sql,
            14 => Self::Yaml,
            _ => Self::PlainText,
        }
    }
}

/// Compact 2-byte lexer state carried across line boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LineState(pub u16);

impl LineState {
    /// Default ground state at the start of a document.
    pub const NORMAL: Self = Self(0);

    const MODE_MASK: u16 = 0x00FF;
    const MODE_TRIPLE_DOUBLE: u16 = 16;
    const MODE_TRIPLE_SINGLE: u16 = 17;
    const MODE_BACKTICK_TEMPLATE: u16 = 18;
    const MODE_RAW_STRING_BASE: u16 = 19; // 19..=24 => 0..=5 '#' delimiters
    const MODE_HTML_COMMENT: u16 = 25;
    const MODE_MD_FENCE: u16 = 26; // high byte stores embedded SyntaxLanguage code

    #[inline]
    const fn mode(self) -> u16 {
        self.0 & Self::MODE_MASK
    }

    #[inline]
    const fn payload(self) -> u16 {
        self.0 >> 8
    }

    #[inline]
    const fn with_payload(mode: u16, payload: u16) -> Self {
        Self((mode & Self::MODE_MASK) | (payload << 8))
    }
}

/// Semantic syntax token classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HighlightToken {
    /// Normal unstyled code or prose.
    Plain,
    /// Declaration/storage keyword (`fn`, `let`, `struct`, `def`, `class`).
    Keyword,
    /// Flow-control keyword (`if`, `else`, `match`, `for`, `return`, `await`).
    ControlKeyword,
    /// Builtin or `UpperCamelCase` type (`u32`, `String`, `Option`, `vec3f`).
    Type,
    /// Builtin value or primitive helper (`Self`, `self`, `super`, `len`, `print`).
    Builtin,
    /// Function or method identifier preceding `(`.
    Function,
    /// Rust/C macro or decorator (`println!`, `@dataclass`, `#include`).
    Macro,
    /// Attribute or lifetime (`#[derive(...)]`, `'static`).
    Attribute,
    /// Boolean/null/constant literal (`true`, `false`, `None`, `NULL`, `MAX_SIZE`).
    Constant,
    /// String or character literal.
    String,
    /// Character escape sequence (`\n`, `\u{...}`).
    Escape,
    /// Integer or floating-point literal.
    Number,
    /// Line or block comment.
    Comment,
    /// Documentation comment (`///`, `//!`, `/**`).
    DocComment,
    /// Arithmetic, comparison, or logical operator.
    Operator,
    /// Delimiter or punctuation (`{`, `}`, `(`, `)`, `,`, `;`).
    Punctuation,
    /// Object key, TOML/YAML key, or CSS property.
    Property,
    /// HTML/XML tag name.
    Tag,
    /// Markdown heading.
    Heading,
    /// Markdown emphasis (`*italic*`).
    Emphasis,
    /// Markdown strong emphasis (`**bold**`).
    Strong,
}

/// One contiguous UTF-8 byte span within a single line and its semantic token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxSpan {
    /// Byte range inside the line (always valid UTF-8 char boundaries).
    pub range: Range<usize>,
    /// Token kind assigned to `range`.
    pub token: HighlightToken,
}

/// Theme palette for syntax tokens, adaptive to dark and light [`crate::Theme`] variants.
#[derive(Debug, Clone, ComponentTheme)]
pub struct SyntaxTheme {
    /// Default code foreground.
    #[theme(default = 0xd4d4d4ff, from = text_primary)]
    pub plain: Rgba,
    /// Declaration keywords.
    #[theme(
        default = 0x569cd6ff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0x569cd6ff) } else { gpui::rgba(0x0000ffff) }"
    )]
    pub keyword: Rgba,
    /// Control-flow keywords.
    #[theme(
        default = 0xc586c0ff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0xc586c0ff) } else { gpui::rgba(0xaf00dbff) }"
    )]
    pub control_keyword: Rgba,
    /// Types and traits.
    #[theme(
        default = 0x4ec9b0ff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0x4ec9b0ff) } else { gpui::rgba(0x267f99ff) }"
    )]
    pub type_name: Rgba,
    /// Builtin identifiers.
    #[theme(default = 0x4fc1ffff, from = info)]
    pub builtin: Rgba,
    /// Function and method calls/definitions.
    #[theme(
        default = 0xdcdcaaff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0xdcdcaaff) } else { gpui::rgba(0x795e26ff) }"
    )]
    pub function: Rgba,
    /// Macros, decorators, and preprocessor directives.
    #[theme(default = 0x569cd6ff, from = accent)]
    pub macro_name: Rgba,
    /// Attributes and lifetimes.
    #[theme(default = 0xce9178ff, from = warning)]
    pub attribute: Rgba,
    /// Constants and booleans.
    #[theme(
        default = 0x4fc1ffff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0x4fc1ffff) } else { gpui::rgba(0x0070c1ff) }"
    )]
    pub constant: Rgba,
    /// String literals.
    #[theme(
        default = 0xce9178ff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0xce9178ff) } else { gpui::rgba(0xa31515ff) }"
    )]
    pub string: Rgba,
    /// Escape sequences inside strings.
    #[theme(default = 0xd7ba7dff, from = warning)]
    pub escape: Rgba,
    /// Numeric literals.
    #[theme(
        default = 0xb5cea8ff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0xb5cea8ff) } else { gpui::rgba(0x098658ff) }"
    )]
    pub number: Rgba,
    /// Line and block comments.
    #[theme(default = 0x6a9955ff, from = text_muted)]
    pub comment: Rgba,
    /// Doc comments.
    #[theme(default = 0x608b4eff, from = success)]
    pub doc_comment: Rgba,
    /// Operators.
    #[theme(default = 0xd4d4d4ff, from = text_secondary)]
    pub operator: Rgba,
    /// Brackets and punctuation.
    #[theme(default = 0x9da5b4ff, from = text_secondary)]
    pub punctuation: Rgba,
    /// Structured keys and properties.
    #[theme(
        default = 0x9cdcfeff,
        from_expr = "if theme.variant.is_dark() { gpui::rgba(0x9cdcfeff) } else { gpui::rgba(0x0451a5ff) }"
    )]
    pub property: Rgba,
    /// Markup tags.
    #[theme(default = 0x569cd6ff, from = error)]
    pub tag: Rgba,
}

impl SyntaxTheme {
    /// Deterministic fast hash of all syntax palette colors for cache keying.
    pub(crate) fn theme_hash(&self) -> u64 {
        use rustc_hash::FxHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = FxHasher::default();
        for color in [
            self.plain,
            self.keyword,
            self.control_keyword,
            self.type_name,
            self.builtin,
            self.function,
            self.macro_name,
            self.attribute,
            self.constant,
            self.string,
            self.escape,
            self.number,
            self.comment,
            self.doc_comment,
            self.operator,
            self.punctuation,
            self.property,
            self.tag,
        ] {
            color.r.to_bits().hash(&mut hasher);
            color.g.to_bits().hash(&mut hasher);
            color.b.to_bits().hash(&mut hasher);
            color.a.to_bits().hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Resolve the foreground [`Rgba`] for `token`.
    pub const fn color_for(&self, token: HighlightToken) -> Rgba {
        match token {
            HighlightToken::Plain => self.plain,
            HighlightToken::Keyword | HighlightToken::Strong => self.keyword,
            HighlightToken::ControlKeyword => self.control_keyword,
            HighlightToken::Type => self.type_name,
            HighlightToken::Builtin => self.builtin,
            HighlightToken::Function => self.function,
            HighlightToken::Macro | HighlightToken::Heading => self.macro_name,
            HighlightToken::Attribute => self.attribute,
            HighlightToken::Constant => self.constant,
            HighlightToken::String => self.string,
            HighlightToken::Escape => self.escape,
            HighlightToken::Number => self.number,
            HighlightToken::Comment | HighlightToken::Emphasis => self.comment,
            HighlightToken::DocComment => self.doc_comment,
            HighlightToken::Operator => self.operator,
            HighlightToken::Punctuation => self.punctuation,
            HighlightToken::Property => self.property,
            HighlightToken::Tag => self.tag,
        }
    }

    /// Convert a semantic token into a GPUI [`HighlightStyle`].
    pub fn style_for(&self, token: HighlightToken) -> HighlightStyle {
        let color = Some(self.color_for(token).into());
        let font_weight = match token {
            HighlightToken::Keyword
            | HighlightToken::ControlKeyword
            | HighlightToken::Heading
            | HighlightToken::Strong => Some(FontWeight::MEDIUM),
            _ => None,
        };
        let font_style = match token {
            HighlightToken::Comment | HighlightToken::DocComment | HighlightToken::Emphasis => {
                Some(FontStyle::Italic)
            }
            _ => None,
        };
        HighlightStyle {
            color,
            font_weight,
            font_style,
            ..Default::default()
        }
    }

    /// Subtle inline background tint for editor diagnostics or match highlights.
    pub fn default_match_bg() -> Rgba {
        rgba(0x515c6a88)
    }
}

/// Stateless entry points for incremental per-line and whole-document lexing.
pub struct LineStateLexer;

impl LineStateLexer {
    /// Tokenize a single `line` (without trailing `\n`) starting in `state`,
    /// returning the outgoing [`LineState`] and non-overlapping [`SyntaxSpan`]s.
    pub fn tokenize_line(
        lang: SyntaxLanguage,
        state: LineState,
        line: &str,
    ) -> (LineState, Vec<SyntaxSpan>) {
        if line.is_empty() {
            return (state, Vec::new());
        }
        match lang {
            SyntaxLanguage::PlainText => (
                LineState::NORMAL,
                vec![SyntaxSpan {
                    range: 0..line.len(),
                    token: HighlightToken::Plain,
                }],
            ),
            SyntaxLanguage::Markdown => lex_markdown_line(state, line),
            SyntaxLanguage::Html => lex_html_line(state, line),
            SyntaxLanguage::Json => (
                LineState::NORMAL,
                lex_code_line(SyntaxLanguage::Json, LineState::NORMAL, line).1,
            ),
            _ => lex_code_line(lang, state, line),
        }
    }

    /// Convert a single line directly into GPUI `(Range<usize>, HighlightStyle)` runs.
    pub fn highlights_for_line(
        lang: SyntaxLanguage,
        state: LineState,
        line: &str,
        theme: &SyntaxTheme,
    ) -> (LineState, Vec<(Range<usize>, HighlightStyle)>) {
        let (next_state, spans) = Self::tokenize_line(lang, state, line);
        let mut out = Vec::with_capacity(spans.len());
        for span in spans {
            if span.token != HighlightToken::Plain && !span.range.is_empty() {
                out.push((span.range, theme.style_for(span.token)));
            }
        }
        (next_state, out)
    }

    /// Tokenize all `\n`-separated lines of `source`.
    pub fn tokenize_document(lang: SyntaxLanguage, source: &str) -> Vec<Vec<SyntaxSpan>> {
        let mut state = LineState::NORMAL;
        let mut lines = Vec::new();
        for raw_line in source.split('\n') {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let (next, spans) = Self::tokenize_line(lang, state, line);
            state = next;
            lines.push(spans);
        }
        lines
    }
}

fn push_span(spans: &mut Vec<SyntaxSpan>, range: Range<usize>, token: HighlightToken) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.token == token
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }
    spans.push(SyntaxSpan { range, token });
}

fn lex_markdown_line(state: LineState, line: &str) -> (LineState, Vec<SyntaxSpan>) {
    let trimmed = line.trim_start();
    let mode = state.mode();

    if mode == LineState::MODE_HTML_COMMENT {
        if let Some(end) = line.find("-->") {
            let close_end = end + 3;
            let mut spans = vec![SyntaxSpan {
                range: 0..close_end,
                token: HighlightToken::Comment,
            }];
            if close_end < line.len() {
                let (next, tail) = lex_markdown_line(LineState::NORMAL, &line[close_end..]);
                for mut s in tail {
                    s.range.start += close_end;
                    s.range.end += close_end;
                    spans.push(s);
                }
                return (next, spans);
            }
            return (LineState::NORMAL, spans);
        }
        return (
            state,
            vec![SyntaxSpan {
                range: 0..line.len(),
                token: HighlightToken::Comment,
            }],
        );
    }

    if mode == LineState::MODE_MD_FENCE {
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            return (
                LineState::NORMAL,
                vec![SyntaxSpan {
                    range: 0..line.len(),
                    token: HighlightToken::Punctuation,
                }],
            );
        }
        let sub_lang = SyntaxLanguage::from_code(state.payload());
        let (_, spans) = LineStateLexer::tokenize_line(sub_lang, LineState::NORMAL, line);
        return (state, spans);
    }

    if let Some(rest) = trimmed
        .strip_prefix("```")
        .or_else(|| trimmed.strip_prefix("~~~"))
    {
        let sub_lang = SyntaxLanguage::from_fence(rest);
        let next = LineState::with_payload(LineState::MODE_MD_FENCE, sub_lang.to_code());
        return (
            next,
            vec![SyntaxSpan {
                range: 0..line.len(),
                token: HighlightToken::Punctuation,
            }],
        );
    }

    if trimmed.starts_with("<!--") {
        if let Some(end) = line.find("-->") {
            let mut spans = Vec::new();
            let comment_start = line.len() - trimmed.len();
            push_span(&mut spans, 0..comment_start, HighlightToken::Plain);
            push_span(&mut spans, comment_start..end + 3, HighlightToken::Comment);
            push_span(&mut spans, end + 3..line.len(), HighlightToken::Plain);
            return (LineState::NORMAL, spans);
        }
        return (
            LineState(LineState::MODE_HTML_COMMENT),
            vec![SyntaxSpan {
                range: 0..line.len(),
                token: HighlightToken::Comment,
            }],
        );
    }

    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        return (
            LineState::NORMAL,
            vec![SyntaxSpan {
                range: 0..line.len(),
                token: HighlightToken::Heading,
            }],
        );
    }

    // Inline code / emphasis highlights for Markdown source editing.
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut plain_start = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            push_span(&mut spans, plain_start..i, HighlightToken::Plain);
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'`' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::String);
            plain_start = i;
        } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            push_span(&mut spans, plain_start..i, HighlightToken::Plain);
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'*') {
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            }
            push_span(&mut spans, start..i, HighlightToken::Strong);
            plain_start = i;
        } else {
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
    }
    push_span(&mut spans, plain_start..line.len(), HighlightToken::Plain);
    (LineState::NORMAL, spans)
}

fn lex_html_line(state: LineState, line: &str) -> (LineState, Vec<SyntaxSpan>) {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut cur_state = state;

    if cur_state.mode() == LineState::MODE_HTML_COMMENT {
        if let Some(pos) = line.find("-->") {
            i = pos + 3;
            push_span(&mut spans, 0..i, HighlightToken::Comment);
            cur_state = LineState::NORMAL;
        } else {
            return (
                cur_state,
                vec![SyntaxSpan {
                    range: 0..line.len(),
                    token: HighlightToken::Comment,
                }],
            );
        }
    }

    while i < bytes.len() {
        if bytes[i..].starts_with(b"<!--") {
            let start = i;
            if let Some(rel) = line[i + 4..].find("-->") {
                i = i + 4 + rel + 3;
                push_span(&mut spans, start..i, HighlightToken::Comment);
            } else {
                push_span(&mut spans, start..bytes.len(), HighlightToken::Comment);
                return (LineState(LineState::MODE_HTML_COMMENT), spans);
            }
        } else if bytes[i] == b'<' {
            let start = i;
            i += 1;
            if i < bytes.len() && bytes[i] == b'/' {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::Punctuation);
            let tag_start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b':' | b'_'))
            {
                i += 1;
            }
            push_span(&mut spans, tag_start..i, HighlightToken::Tag);
            while i < bytes.len() && bytes[i] != b'>' {
                if bytes[i] == b'"' || bytes[i] == b'\'' {
                    let quote = bytes[i];
                    let s_start = i;
                    i += 1;
                    while i < bytes.len() && bytes[i] != quote {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    push_span(&mut spans, s_start..i, HighlightToken::String);
                } else if bytes[i].is_ascii_alphabetic() {
                    let a_start = i;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || matches!(bytes[i], b'-' | b':' | b'_'))
                    {
                        i += 1;
                    }
                    push_span(&mut spans, a_start..i, HighlightToken::Attribute);
                } else {
                    let p_start = i;
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                    push_span(&mut spans, p_start..i, HighlightToken::Punctuation);
                }
            }
            if i < bytes.len() && bytes[i] == b'>' {
                push_span(&mut spans, i..i + 1, HighlightToken::Punctuation);
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
            push_span(&mut spans, start..i, HighlightToken::Plain);
        }
    }

    (cur_state, spans)
}

fn lex_code_line(
    lang: SyntaxLanguage,
    state: LineState,
    line: &str,
) -> (LineState, Vec<SyntaxSpan>) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut spans = Vec::new();
    let nested_comments = matches!(lang, SyntaxLanguage::Rust | SyntaxLanguage::Wgsl);
    let c_block_comments = matches!(
        lang,
        SyntaxLanguage::Rust
            | SyntaxLanguage::JavaScript
            | SyntaxLanguage::TypeScript
            | SyntaxLanguage::Wgsl
            | SyntaxLanguage::Cpp
            | SyntaxLanguage::Css
            | SyntaxLanguage::Sql
            | SyntaxLanguage::Json
    );

    // 1. Resume multi-line states carried from previous line.
    let mode = state.mode();
    if (1..=15).contains(&mode) {
        let mut depth = mode;
        let start = 0;
        while i < len && depth > 0 {
            if nested_comments && i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                depth = (depth + 1).min(15);
                i += 2;
            } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                depth -= 1;
                i += 2;
            } else {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
        push_span(&mut spans, start..i, HighlightToken::Comment);
        if depth > 0 {
            return (LineState(depth), spans);
        }
    } else if mode == LineState::MODE_TRIPLE_DOUBLE || mode == LineState::MODE_TRIPLE_SINGLE {
        let delim: &[u8; 3] = if mode == LineState::MODE_TRIPLE_DOUBLE {
            b"\"\"\""
        } else {
            b"'''"
        };
        let start = 0;
        let mut closed = false;
        while i < len {
            if bytes[i] == b'\\' && i + 1 < len {
                let esc_len = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                i += 1 + esc_len;
            } else if bytes[i..].starts_with(delim) {
                i += 3;
                closed = true;
                break;
            } else {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
        push_span(&mut spans, start..i, HighlightToken::String);
        if !closed {
            return (state, spans);
        }
    } else if mode == LineState::MODE_BACKTICK_TEMPLATE {
        let start = 0;
        let mut closed = false;
        while i < len {
            if bytes[i] == b'\\' && i + 1 < len {
                let esc_len = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                i += 1 + esc_len;
            } else if bytes[i] == b'`' {
                i += 1;
                closed = true;
                break;
            } else {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
        push_span(&mut spans, start..i, HighlightToken::String);
        if !closed {
            return (state, spans);
        }
    } else if (LineState::MODE_RAW_STRING_BASE..=LineState::MODE_RAW_STRING_BASE + 5)
        .contains(&mode)
    {
        let hashes = (mode - LineState::MODE_RAW_STRING_BASE) as usize;
        let start = 0;
        let mut closed = false;
        while i < len {
            if bytes[i] == b'"'
                && i + 1 + hashes <= len
                && bytes[i + 1..i + 1 + hashes].iter().all(|&b| b == b'#')
            {
                i += 1 + hashes;
                closed = true;
                break;
            }
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
        push_span(&mut spans, start..i, HighlightToken::String);
        if !closed {
            return (state, spans);
        }
    }

    // 2. Normal ground-state scan across the remainder of the line.
    let mut prev_was_fn_kw = false;
    while i < len {
        let b = bytes[i];

        // Whitespace
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::Plain);
            continue;
        }

        // Line comments: //, ///, //!
        if c_block_comments
            && lang != SyntaxLanguage::Css
            && lang != SyntaxLanguage::Sql
            && i + 1 < len
            && b == b'/'
            && bytes[i + 1] == b'/'
        {
            let is_doc = i + 2 < len && matches!(bytes[i + 2], b'/' | b'!');
            push_span(
                &mut spans,
                i..len,
                if is_doc {
                    HighlightToken::DocComment
                } else {
                    HighlightToken::Comment
                },
            );
            return (LineState::NORMAL, spans);
        }

        // SQL `--` comments
        if lang == SyntaxLanguage::Sql && i + 1 < len && b == b'-' && bytes[i + 1] == b'-' {
            push_span(&mut spans, i..len, HighlightToken::Comment);
            return (LineState::NORMAL, spans);
        }

        // Hash comments or Rust/C preprocessor/attributes
        if b == b'#' {
            match lang {
                SyntaxLanguage::Python
                | SyntaxLanguage::Toml
                | SyntaxLanguage::Shell
                | SyntaxLanguage::Yaml => {
                    push_span(&mut spans, i..len, HighlightToken::Comment);
                    return (LineState::NORMAL, spans);
                }
                SyntaxLanguage::Rust => {
                    if i + 1 < len
                        && (bytes[i + 1] == b'['
                            || (bytes[i + 1] == b'!' && bytes.get(i + 2) == Some(&b'[')))
                    {
                        let start = i;
                        let mut bracket_depth = 0usize;
                        while i < len {
                            if bytes[i] == b'[' {
                                bracket_depth += 1;
                            } else if bytes[i] == b']' {
                                bracket_depth = bracket_depth.saturating_sub(1);
                                if bracket_depth == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                            i += ch_len;
                        }
                        push_span(&mut spans, start..i, HighlightToken::Attribute);
                        continue;
                    }
                }
                SyntaxLanguage::Cpp => {
                    let start = i;
                    i += 1;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                        i += 1;
                    }
                    push_span(&mut spans, start..i, HighlightToken::Macro);
                    continue;
                }
                _ => {}
            }
        }

        // Block comments: /* ... */
        if c_block_comments && i + 1 < len && b == b'/' && bytes[i + 1] == b'*' {
            let start = i;
            let is_doc = i + 2 < len && bytes[i + 2] == b'*' && bytes.get(i + 3) != Some(&b'/');
            let tok = if is_doc {
                HighlightToken::DocComment
            } else {
                HighlightToken::Comment
            };
            i += 2;
            let mut depth = 1u16;
            while i < len && depth > 0 {
                if nested_comments && i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth = (depth + 1).min(15);
                    i += 2;
                } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
            }
            push_span(&mut spans, start..i, tok);
            if depth > 0 {
                return (LineState(depth), spans);
            }
            continue;
        }

        // Rust raw string r#"..."#
        if lang == SyntaxLanguage::Rust && b == b'r' {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' && hashes < 5 {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                let start = i;
                i = j + 1;
                let mut closed = false;
                while i < len {
                    if bytes[i] == b'"'
                        && i + 1 + hashes <= len
                        && bytes[i + 1..i + 1 + hashes].iter().all(|&hb| hb == b'#')
                    {
                        i += 1 + hashes;
                        closed = true;
                        break;
                    }
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
                push_span(&mut spans, start..i, HighlightToken::String);
                if !closed {
                    return (
                        LineState(LineState::MODE_RAW_STRING_BASE + hashes as u16),
                        spans,
                    );
                }
                continue;
            }
        }

        // Python / TOML triple-quoted strings
        if matches!(lang, SyntaxLanguage::Python | SyntaxLanguage::Toml)
            && (bytes[i..].starts_with(b"\"\"\"") || bytes[i..].starts_with(b"'''"))
        {
            let triple_double = bytes[i] == b'"';
            let delim: &[u8; 3] = if triple_double { b"\"\"\"" } else { b"'''" };
            let start = i;
            i += 3;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    let esc_len = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += 1 + esc_len;
                } else if bytes[i..].starts_with(delim) {
                    i += 3;
                    closed = true;
                    break;
                } else {
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
            }
            push_span(&mut spans, start..i, HighlightToken::String);
            if !closed {
                return (
                    LineState(if triple_double {
                        LineState::MODE_TRIPLE_DOUBLE
                    } else {
                        LineState::MODE_TRIPLE_SINGLE
                    }),
                    spans,
                );
            }
            continue;
        }

        // JS/TS template literal `...`
        if matches!(
            lang,
            SyntaxLanguage::JavaScript | SyntaxLanguage::TypeScript
        ) && b == b'`'
        {
            let start = i;
            i += 1;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    let esc_len = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += 1 + esc_len;
                } else if bytes[i] == b'`' {
                    i += 1;
                    closed = true;
                    break;
                } else {
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
            }
            push_span(&mut spans, start..i, HighlightToken::String);
            if !closed {
                return (LineState(LineState::MODE_BACKTICK_TEMPLATE), spans);
            }
            continue;
        }

        // Rust lifetimes vs char literals
        if lang == SyntaxLanguage::Rust
            && b == b'\''
            && let Some(after_quote) = line[i + 1..].chars().next()
            && (after_quote.is_alphabetic() || after_quote == '_')
        {
            let ident_end = i
                + 1
                + line[i + 1..]
                    .char_indices()
                    .take_while(|&(_, c)| c.is_alphanumeric() || c == '_')
                    .last()
                    .map_or(0, |(idx, c)| idx + c.len_utf8());
            if bytes.get(ident_end) != Some(&b'\'') {
                push_span(&mut spans, i..ident_end, HighlightToken::Attribute);
                i = ident_end;
                continue;
            }
        }

        // Single or double quoted string / char literal
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            let mut seg_start = start;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    push_span(&mut spans, seg_start..i, HighlightToken::String);
                    let esc_start = i;
                    let esc_len = line[i + 1..].chars().next().map_or(1, char::len_utf8);
                    i += 1 + esc_len;
                    push_span(&mut spans, esc_start..i, HighlightToken::Escape);
                    seg_start = i;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
            }
            push_span(&mut spans, seg_start..i, HighlightToken::String);
            // Check JSON / YAML `"key":` property pattern
            if quote == b'"' && matches!(lang, SyntaxLanguage::Json | SyntaxLanguage::Yaml) {
                let mut k = i;
                while k < len && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < len && bytes[k] == b':' {
                    for s in spans.iter_mut().rev() {
                        if s.range.start >= start {
                            if s.token == HighlightToken::String {
                                s.token = HighlightToken::Property;
                            }
                        } else {
                            break;
                        }
                    }
                }
            }
            continue;
        }

        // Decorators / WGSL attributes `@...`
        if b == b'@'
            && matches!(
                lang,
                SyntaxLanguage::Python
                    | SyntaxLanguage::TypeScript
                    | SyntaxLanguage::JavaScript
                    | SyntaxLanguage::Wgsl
            )
        {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.')) {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::Attribute);
            continue;
        }

        // Shell `$VAR` / `${VAR}`
        if lang == SyntaxLanguage::Shell && b == b'$' {
            let start = i;
            i += 1;
            if i < len && bytes[i] == b'{' {
                while i < len && bytes[i] != b'}' {
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
                if i < len {
                    i += 1;
                }
            } else {
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            push_span(&mut spans, start..i, HighlightToken::Constant);
            continue;
        }

        // Numeric literals (hex, binary, octal, decimal, float, scientific)
        if b.is_ascii_digit() {
            let start = i;
            if b == b'0'
                && i + 1 < len
                && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            {
                i += 2;
                while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
            } else {
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
                if i < len && bytes[i] == b'.' && bytes.get(i + 1).is_none_or(u8::is_ascii_digit) {
                    i += 1;
                    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                }
                if i < len && matches!(bytes[i], b'e' | b'E') {
                    i += 1;
                    if i < len && matches!(bytes[i], b'+' | b'-') {
                        i += 1;
                    }
                    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                }
            }
            // Numeric type suffix (`u32`, `f64`, `px`, etc.)
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::Number);
            continue;
        }

        // Identifiers, keywords, types, functions, macros, properties
        let first_ch = line[i..].chars().next().unwrap_or('\0');
        if first_ch.is_alphabetic() || first_ch == '_' {
            let start = i;
            i += first_ch.len_utf8();
            while i < len {
                let ch = line[i..].chars().next().unwrap_or('\0');
                if ch.is_alphanumeric()
                    || ch == '_'
                    || (matches!(
                        lang,
                        SyntaxLanguage::Toml | SyntaxLanguage::Yaml | SyntaxLanguage::Css
                    ) && ch == '-')
                {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            let ident = &line[start..i];

            // Rust macro `foo!`
            if lang == SyntaxLanguage::Rust && i < len && bytes[i] == b'!' {
                i += 1;
                push_span(&mut spans, start..i, HighlightToken::Macro);
                continue;
            }

            let mut after_ws = i;
            while after_ws < len && bytes[after_ws].is_ascii_whitespace() {
                after_ws += 1;
            }
            let next_non_ws = bytes.get(after_ws).copied();

            // TOML / YAML / CSS key check (`key =` or `key:`)
            if (matches!(lang, SyntaxLanguage::Toml) && next_non_ws == Some(b'='))
                || (matches!(lang, SyntaxLanguage::Yaml | SyntaxLanguage::Css)
                    && next_non_ws == Some(b':'))
            {
                prev_was_fn_kw = false;
                push_span(&mut spans, start..i, HighlightToken::Property);
                continue;
            }

            let tok = if prev_was_fn_kw {
                HighlightToken::Function
            } else {
                classify_identifier(lang, ident, next_non_ws)
            };
            prev_was_fn_kw = matches!(
                (lang, ident),
                (SyntaxLanguage::Rust | SyntaxLanguage::Wgsl, "fn")
                    | (SyntaxLanguage::Python, "def")
                    | (
                        SyntaxLanguage::JavaScript
                            | SyntaxLanguage::TypeScript
                            | SyntaxLanguage::Shell,
                        "function"
                    )
            );
            push_span(&mut spans, start..i, tok);
            continue;
        }

        // Operators vs Punctuation
        if matches!(
            b,
            b'+' | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'='
                | b'!'
                | b'<'
                | b'>'
                | b'&'
                | b'|'
                | b'^'
                | b'~'
                | b'?'
        ) {
            let start = i;
            while i < len
                && matches!(
                    bytes[i],
                    b'+' | b'-'
                        | b'*'
                        | b'/'
                        | b'%'
                        | b'='
                        | b'!'
                        | b'<'
                        | b'>'
                        | b'&'
                        | b'|'
                        | b'^'
                        | b'~'
                        | b'?'
                )
            {
                i += 1;
            }
            push_span(&mut spans, start..i, HighlightToken::Operator);
            continue;
        }

        let start = i;
        let ch_len = first_ch.len_utf8().max(1);
        i += ch_len;
        push_span(&mut spans, start..i, HighlightToken::Punctuation);
    }

    (LineState::NORMAL, spans)
}

fn classify_identifier(
    lang: SyntaxLanguage,
    ident: &str,
    next_non_ws: Option<u8>,
) -> HighlightToken {
    if is_constant_keyword(lang, ident) {
        return HighlightToken::Constant;
    }
    if is_control_keyword(lang, ident) {
        return HighlightToken::ControlKeyword;
    }
    if is_declaration_keyword(lang, ident) {
        return HighlightToken::Keyword;
    }
    if is_builtin_type(lang, ident) {
        return HighlightToken::Type;
    }
    if is_builtin_ident(lang, ident) {
        return HighlightToken::Builtin;
    }
    if next_non_ws == Some(b'(') {
        return HighlightToken::Function;
    }
    // SCREAMING_SNAKE_CASE constants (at least 2 chars and contains uppercase)
    if ident.len() >= 2
        && ident.bytes().any(|b| b.is_ascii_uppercase())
        && ident
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return HighlightToken::Constant;
    }
    // UpperCamelCase type heuristic
    if ident.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) {
        return HighlightToken::Type;
    }
    HighlightToken::Plain
}

fn is_constant_keyword(lang: SyntaxLanguage, ident: &str) -> bool {
    match lang {
        SyntaxLanguage::Sql => {
            ident.eq_ignore_ascii_case("true")
                || ident.eq_ignore_ascii_case("false")
                || ident.eq_ignore_ascii_case("null")
        }
        SyntaxLanguage::Python => matches!(ident, "True" | "False" | "None"),
        _ => matches!(
            ident,
            "true"
                | "false"
                | "null"
                | "nullptr"
                | "undefined"
                | "NaN"
                | "Infinity"
                | "None"
                | "Some"
                | "Ok"
                | "Err"
        ),
    }
}

fn is_control_keyword(lang: SyntaxLanguage, ident: &str) -> bool {
    match lang {
        SyntaxLanguage::Rust => matches!(
            ident,
            "if" | "else"
                | "match"
                | "for"
                | "while"
                | "loop"
                | "break"
                | "continue"
                | "return"
                | "await"
                | "yield"
                | "try"
        ),
        SyntaxLanguage::Python => matches!(
            ident,
            "if" | "elif"
                | "else"
                | "match"
                | "case"
                | "for"
                | "while"
                | "break"
                | "continue"
                | "return"
                | "yield"
                | "raise"
                | "try"
                | "except"
                | "finally"
                | "with"
                | "await"
                | "pass"
                | "assert"
        ),
        SyntaxLanguage::JavaScript | SyntaxLanguage::TypeScript => matches!(
            ident,
            "if" | "else"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "return"
                | "throw"
                | "try"
                | "catch"
                | "finally"
                | "await"
                | "yield"
        ),
        SyntaxLanguage::Wgsl | SyntaxLanguage::Cpp => matches!(
            ident,
            "if" | "else"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "return"
                | "discard"
                | "goto"
                | "co_await"
                | "co_return"
                | "co_yield"
        ),
        SyntaxLanguage::Shell => matches!(
            ident,
            "if" | "then"
                | "elif"
                | "else"
                | "fi"
                | "case"
                | "esac"
                | "for"
                | "while"
                | "until"
                | "do"
                | "done"
                | "in"
                | "return"
                | "exit"
        ),
        SyntaxLanguage::Sql => {
            matches!(
                ident.to_ascii_uppercase().as_str(),
                "CASE" | "WHEN" | "THEN" | "ELSE" | "END"
            )
        }
        _ => false,
    }
}

fn is_declaration_keyword(lang: SyntaxLanguage, ident: &str) -> bool {
    match lang {
        SyntaxLanguage::Rust => matches!(
            ident,
            "fn" | "let"
                | "mut"
                | "const"
                | "static"
                | "struct"
                | "enum"
                | "trait"
                | "impl"
                | "type"
                | "mod"
                | "use"
                | "pub"
                | "crate"
                | "where"
                | "async"
                | "unsafe"
                | "extern"
                | "ref"
                | "move"
                | "dyn"
                | "as"
                | "in"
        ),
        SyntaxLanguage::Python => matches!(
            ident,
            "def"
                | "class"
                | "async"
                | "lambda"
                | "import"
                | "from"
                | "as"
                | "global"
                | "nonlocal"
                | "del"
                | "in"
                | "is"
                | "and"
                | "or"
                | "not"
        ),
        SyntaxLanguage::JavaScript | SyntaxLanguage::TypeScript => matches!(
            ident,
            "function"
                | "const"
                | "let"
                | "var"
                | "class"
                | "extends"
                | "implements"
                | "interface"
                | "type"
                | "enum"
                | "namespace"
                | "import"
                | "export"
                | "from"
                | "as"
                | "async"
                | "new"
                | "typeof"
                | "instanceof"
                | "keyof"
                | "readonly"
                | "public"
                | "private"
                | "protected"
                | "static"
                | "get"
                | "set"
                | "in"
                | "of"
        ),
        SyntaxLanguage::Wgsl => matches!(
            ident,
            "fn" | "let"
                | "var"
                | "const"
                | "override"
                | "struct"
                | "alias"
                | "enable"
                | "Uniform"
                | "storage"
                | "uniform"
                | "workgroup"
                | "private"
                | "function"
                | "read"
                | "write"
                | "read_write"
        ),
        SyntaxLanguage::Cpp => matches!(
            ident,
            "auto"
                | "const"
                | "constexpr"
                | "consteval"
                | "static"
                | "extern"
                | "inline"
                | "virtual"
                | "override"
                | "final"
                | "struct"
                | "class"
                | "enum"
                | "union"
                | "namespace"
                | "using"
                | "typedef"
                | "template"
                | "typename"
                | "concept"
                | "requires"
                | "public"
                | "private"
                | "protected"
                | "friend"
                | "new"
                | "delete"
                | "sizeof"
                | "alignof"
                | "noexcept"
                | "operator"
                | "explicit"
                | "mutable"
        ),
        SyntaxLanguage::Shell => matches!(
            ident,
            "function"
                | "local"
                | "export"
                | "readonly"
                | "declare"
                | "typeset"
                | "source"
                | "unset"
                | "set"
        ),
        SyntaxLanguage::Sql => matches!(
            ident.to_ascii_uppercase().as_str(),
            "SELECT"
                | "FROM"
                | "WHERE"
                | "GROUP"
                | "BY"
                | "HAVING"
                | "ORDER"
                | "LIMIT"
                | "OFFSET"
                | "JOIN"
                | "LEFT"
                | "RIGHT"
                | "INNER"
                | "OUTER"
                | "FULL"
                | "CROSS"
                | "ON"
                | "AS"
                | "INSERT"
                | "INTO"
                | "VALUES"
                | "UPDATE"
                | "SET"
                | "DELETE"
                | "CREATE"
                | "ALTER"
                | "DROP"
                | "TABLE"
                | "INDEX"
                | "VIEW"
                | "WITH"
                | "UNION"
                | "ALL"
                | "DISTINCT"
                | "AND"
                | "OR"
                | "NOT"
                | "IN"
                | "IS"
                | "LIKE"
                | "BETWEEN"
                | "EXISTS"
                | "PRIMARY"
                | "KEY"
                | "FOREIGN"
                | "REFERENCES"
                | "ASC"
                | "DESC"
        ),
        _ => false,
    }
}

fn is_builtin_type(lang: SyntaxLanguage, ident: &str) -> bool {
    match lang {
        SyntaxLanguage::Rust => matches!(
            ident,
            "u8" | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "bool"
                | "char"
                | "str"
        ),
        SyntaxLanguage::TypeScript => matches!(
            ident,
            "string"
                | "number"
                | "boolean"
                | "bigint"
                | "symbol"
                | "any"
                | "unknown"
                | "never"
                | "void"
                | "object"
        ),
        SyntaxLanguage::Python => matches!(
            ident,
            "int" | "float" | "str" | "bool" | "bytes" | "list" | "dict" | "set" | "tuple"
        ),
        SyntaxLanguage::Wgsl => matches!(
            ident,
            "f16"
                | "f32"
                | "i32"
                | "u32"
                | "bool"
                | "vec2"
                | "vec3"
                | "vec4"
                | "vec2f"
                | "vec3f"
                | "vec4f"
                | "vec2u"
                | "vec3u"
                | "vec4u"
                | "vec2i"
                | "vec3i"
                | "vec4i"
                | "mat2x2"
                | "mat3x3"
                | "mat4x4"
                | "mat3x3f"
                | "mat4x4f"
                | "array"
                | "atomic"
                | "ptr"
                | "sampler"
                | "texture_2d"
                | "texture_3d"
                | "texture_storage_2d"
        ),
        SyntaxLanguage::Cpp => matches!(
            ident,
            "void"
                | "bool"
                | "char"
                | "short"
                | "int"
                | "long"
                | "float"
                | "double"
                | "signed"
                | "unsigned"
                | "size_t"
                | "ssize_t"
                | "int8_t"
                | "int16_t"
                | "int32_t"
                | "int64_t"
                | "uint8_t"
                | "uint16_t"
                | "uint32_t"
                | "uint64_t"
                | "uintptr_t"
        ),
        _ => false,
    }
}

fn is_builtin_ident(lang: SyntaxLanguage, ident: &str) -> bool {
    match lang {
        SyntaxLanguage::Rust => matches!(ident, "self" | "Self" | "super"),
        SyntaxLanguage::Python => matches!(ident, "self" | "cls"),
        SyntaxLanguage::JavaScript | SyntaxLanguage::TypeScript => {
            matches!(ident, "this" | "super" | "console" | "window" | "document")
        }
        SyntaxLanguage::Cpp => matches!(ident, "this" | "std"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_detection_covers_fences_and_extensions() {
        assert_eq!(
            SyntaxLanguage::from_fence("rust,no_run"),
            SyntaxLanguage::Rust
        );
        assert_eq!(SyntaxLanguage::from_fence("py"), SyntaxLanguage::Python);
        assert_eq!(
            SyntaxLanguage::from_extension(".tsx"),
            SyntaxLanguage::TypeScript
        );
        assert_eq!(SyntaxLanguage::from_extension("wgsl"), SyntaxLanguage::Wgsl);
        assert_eq!(SyntaxLanguage::Rust.line_comment_prefix(), Some("//"));
    }

    #[test]
    fn rust_nested_block_comments_and_lifetimes_converge() {
        let (s1, spans1) = LineStateLexer::tokenize_line(
            SyntaxLanguage::Rust,
            LineState::NORMAL,
            "/* outer /* nested",
        );
        assert_ne!(s1, LineState::NORMAL);
        assert_eq!(spans1[0].token, HighlightToken::Comment);

        let (s2, _) = LineStateLexer::tokenize_line(SyntaxLanguage::Rust, s1, "still nested */");
        assert_ne!(s2, LineState::NORMAL);

        let (s3, spans3) = LineStateLexer::tokenize_line(
            SyntaxLanguage::Rust,
            s2,
            "end */ pub fn greet<'a>(x: &'a str) {}",
        );
        assert_eq!(s3, LineState::NORMAL);
        assert!(spans3.iter().any(|s| s.token == HighlightToken::Keyword));
        assert!(spans3.iter().any(|s| s.token == HighlightToken::Function));
        assert!(spans3.iter().any(|s| s.token == HighlightToken::Attribute));
    }

    #[test]
    fn python_triple_quotes_and_unicode_preserve_char_boundaries() {
        let line1 = "doc = \"\"\"héllo 🚀";
        let (s1, spans1) =
            LineStateLexer::tokenize_line(SyntaxLanguage::Python, LineState::NORMAL, line1);
        assert_ne!(s1, LineState::NORMAL);
        for span in &spans1 {
            assert!(line1.is_char_boundary(span.range.start));
            assert!(line1.is_char_boundary(span.range.end));
        }
        let (s2, spans2) =
            LineStateLexer::tokenize_line(SyntaxLanguage::Python, s1, "world\"\"\" # trailing");
        assert_eq!(s2, LineState::NORMAL);
        assert!(spans2.iter().any(|s| s.token == HighlightToken::String));
        assert!(spans2.iter().any(|s| s.token == HighlightToken::Comment));
    }
}
