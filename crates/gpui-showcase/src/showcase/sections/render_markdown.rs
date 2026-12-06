use super::prelude::*;
use gpui_ui_kit::{CodeEditor, MarkdownView, SyntaxLanguage};

const RICH_MARKDOWN_SAMPLE: &str = r#"# GPUI MarkdownView & CodeEditor

Shipped with single-pass `pulldown-cmark` AST caching, syntax-highlighted fences, GFM tables, alerts, LaTeX math, and native `Scene2D` Mermaid diagrams.

> [!TIP]
> Zero re-parsing on hover, scroll, or link navigation — `Arc<MarkdownDocument>` stays cached per `(source_hash, len)`.

## Task Checklist & Inline Formatting

- [x] Nested **bold _italic_** spans, ~~strikethrough~~, `inline_code()`, and <kbd>Cmd</kbd>+<kbd>F</kbd>
- [x] Display & inline math such as $E = mc^2$ and $\sum_{i=1}^{n} \alpha_i$
- [ ] Streaming tail buffer (`MarkdownStreamBuffer`)

$$\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$$

## Aligned GFM Table

| Crate | Algorithm | Complexity |
| :--- | :---: | ---: |
| `gpui-ui-kit` | B-Tree `TextRope` + Fenwick `WrapMap` | $O(\log N)$ |
| `gpui-d3rs` | Wang Front-Chain Circle Pack | $O(N)$ |
| `gpui-px` | Separable 2D KDE & Marching Squares | $O(N + WH)$ |

## Native Mermaid Architecture Diagram

```mermaid
flowchart LR
    Source["Markdown Source"] --> Parser["pulldown-cmark AST"]
    Parser --> Blocks["GFM + Math + Code"]
    Parser --> Diagram["Scene2D Mermaid"]
```

```rust
pub fn quadratic_discriminant(a: f64, b: f64, c: f64) -> f64 {
    b * b - 4.0 * a * c
}
```
"#;

const SAMPLE_EDITOR_RUST: &str = r"//! Interactive GPUI CodeEditor demo (multi-cursor: Cmd/Ctrl+D, Find: Cmd/Ctrl+F)
use gpui_ui_kit::{CodeEditor, SyntaxLanguage, TextRope};

pub struct EditorBufferMetrics {
    pub lines: usize,
    pub utf16_len: usize,
}

pub fn inspect_rope(source: &str) -> EditorBufferMetrics {
    let rope = TextRope::from_str(source);
    EditorBufferMetrics {
        lines: rope.line_count(),
        utf16_len: rope.summary().utf16_cu,
    }
}
";

impl Showcase {
    pub(crate) fn render_markdown_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section_title = cx.t(TranslationKey::SectionMarkdown);

        VStack::new()
            .spacing(StackSpacing::Lg)
            .child(self.section_header(section_title))
            .child(
                Text::new("Rich GFM, LaTeX Math, & Mermaid Visualization (MarkdownView):")
                    .weight(TextWeight::Semibold),
            )
            .child(MarkdownView::new("markdown-rich-view", RICH_MARKDOWN_SAMPLE).show_toc(true))
            .child(
                Text::new("Multi-Cursor Virtualized CodeEditor (Rust syntax, folding & minimap):")
                    .weight(TextWeight::Semibold),
            )
            .child(
                CodeEditor::uncontrolled(
                    "showcase-code-editor",
                    SAMPLE_EDITOR_RUST,
                    SyntaxLanguage::Rust,
                )
                .minimap(true)
                .height(px(260.0)),
            )
            // Compact / Large presets
            .child(Text::new("Sizes:").weight(TextWeight::Semibold))
            .child(
                Markdown::new("markdown-sm", "## Compact\n\nSmall prose.")
                    .size(MarkdownSize::Sm),
            )
            .child(
                Markdown::new("markdown-lg", "## Large\n\nLarge prose.")
                    .size(MarkdownSize::Lg),
            )
    }
}
