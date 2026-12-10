//! Native inline text shaping, keycaps, inline math, footnotes, and keyboard-accessible Markdown links.

// Rust guideline compliant 2026-02-21
use super::MarkdownTheme;
use super::math::format_inline_math;
use crate::accessibility::{AriaProps, AriaRole, apply_native_accessibility};
use crate::theme::ThemeExt;
use crate::tooltip::Tooltip;
use gpui::prelude::*;
use gpui::{
    App, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, Rgba, SharedString,
    StrikethroughStyle, StyledText, UnderlineStyle, Window, div, px,
};
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Inline span style attributes accumulated during Markdown parsing.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct InlineStyle {
    /// Strong emphasis (`**bold**`).
    pub bold: bool,
    /// Emphasis (`*italic*`).
    pub italic: bool,
    /// Inline code span (`` `code` ``).
    pub code: bool,
    /// Inline keyboard keycap (`<kbd>Ctrl</kbd>`).
    pub kbd: bool,
    /// Strikethrough (`~~deleted~~`).
    pub strike: bool,
    /// Footnote superscript reference (`[^id]`).
    pub superscript: bool,
    /// Inline math expression (`$...$`).
    pub math: bool,
    /// Link destination URL or `#slug` anchor.
    pub link: Option<SharedString>,
}

/// Immutable, pre-parsed inline text and style spans shared across frames without re-parsing.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct InlineRuns {
    /// Flattened visible UTF-8 text.
    pub text: SharedString,
    /// Non-overlapping UTF-8 byte ranges into `text` paired with their inline styles.
    pub spans: Arc<[(Range<usize>, InlineStyle)]>,
}

impl InlineRuns {
    /// Returns true if there is no visible text.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Plain UTF-8 text slice.
    pub fn as_str(&self) -> &str {
        self.text.as_ref()
    }
}

/// Mutable accumulator used during single-pass `pulldown_cmark` parsing to construct [`InlineRuns`].
#[derive(Default, Debug, Clone)]
pub struct InlineBuilder {
    text: String,
    spans: Vec<(Range<usize>, InlineStyle)>,
}

impl InlineBuilder {
    /// Append `segment` with `style`, coalescing adjacent identical styles.
    pub fn append(&mut self, segment: &str, style: &InlineStyle) {
        if segment.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(segment);
        if let Some((range, previous)) = self.spans.last_mut()
            && previous == style
        {
            range.end = self.text.len();
        } else {
            self.spans.push((start..self.text.len(), style.clone()));
        }
    }

    /// Returns true if nothing has been appended yet (or only whitespace if checked via `text()`).
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Current accumulated plain text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Strip a leading prefix from accumulated text and adjust span byte ranges accordingly.
    pub fn strip_leading_bytes(&mut self, mut byte_count: usize) {
        byte_count = byte_count.min(self.text.len());
        while byte_count < self.text.len() && !self.text.is_char_boundary(byte_count) {
            byte_count += 1;
        }
        if byte_count == 0 {
            return;
        }
        self.text.drain(..byte_count);
        let mut retained = Vec::with_capacity(self.spans.len());
        for (range, style) in self.spans.drain(..) {
            if range.end <= byte_count {
                continue;
            }
            let new_start = range.start.saturating_sub(byte_count);
            let new_end = range.end - byte_count;
            if new_start < new_end {
                retained.push((new_start..new_end, style));
            }
        }
        self.spans = retained;
    }

    /// Finalize into an immutable [`InlineRuns`].
    pub fn finish(self) -> InlineRuns {
        InlineRuns {
            text: SharedString::from(self.text),
            spans: Arc::from(self.spans),
        }
    }
}

/// Convert a positive integer into Unicode superscript digits (`12` -> `"¹²"`).
pub fn format_superscript_number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() * 3 + 2);
    for ch in digits.chars() {
        out.push(match ch {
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
            _ => ch,
        });
    }
    out
}

/// Interpret inline HTML tags safely (`<!-- ... -->` stripped, `<br>` -> `\n`, `<kbd>` styled,
/// unknown tags rendered as inert literal text).
pub fn handle_inline_html_token(
    raw_html: &str,
    style: &mut InlineStyle,
    in_comment: &mut bool,
    builder: &mut InlineBuilder,
) {
    let mut rest = raw_html;
    while !rest.is_empty() {
        if *in_comment {
            if let Some(end_idx) = rest.find("-->") {
                *in_comment = false;
                rest = &rest[end_idx + 3..];
                continue;
            }
            return;
        }
        if let Some(comment_idx) = rest.find("<!--") {
            let before = &rest[..comment_idx];
            if !before.is_empty() {
                process_single_inline_tag(before, style, builder);
            }
            let after_open = &rest[comment_idx + 4..];
            if let Some(close_idx) = after_open.find("-->") {
                rest = &after_open[close_idx + 3..];
                continue;
            }
            *in_comment = true;
            return;
        }
        process_single_inline_tag(rest, style, builder);
        break;
    }
}

fn process_single_inline_tag(tag_str: &str, style: &mut InlineStyle, builder: &mut InlineBuilder) {
    let trimmed = tag_str.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "<br>" | "<br/>" | "<br />") {
        builder.append("\n", style);
    } else if lower == "<kbd>" {
        style.kbd = true;
    } else if lower == "</kbd>" {
        style.kbd = false;
    } else if matches!(lower.as_str(), "<sub>" | "</sub>" | "<sup>" | "</sup>") {
        // Formatting wrapper stripped cleanly; inner text preserved.
    } else {
        builder.append(tag_str, style);
    }
}

/// Returns true only for safe external URL schemes (`https://`, `http://`, `mailto:`).
///
/// Agent and user Markdown output is untrusted; arbitrary OS/script schemes such as
/// `javascript:` and `file://` are strictly rejected.
pub fn openable(url: &str) -> bool {
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
        && !url.chars().any(char::is_control)
}

/// Returns true for safe intra-document `#slug` anchor targets.
pub fn is_safe_anchor(url: &str) -> bool {
    url.starts_with('#') && url.len() > 1 && !url.chars().any(char::is_control)
}

/// Returns true when a link is allowed to be interactive (`http(s)://`, `mailto:`, or `#slug`).
pub fn is_navigable_link(url: &str) -> bool {
    openable(url) || is_safe_anchor(url)
}

/// Parse standalone inline Markdown into [`InlineRuns`] (used by legacy [`super::Markdown`] and helpers).
pub fn parse_inline_runs(source: &str) -> InlineRuns {
    let mut builder = InlineBuilder::default();
    let mut style = InlineStyle::default();
    let mut stack = Vec::new();
    let mut in_comment = false;
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_MATH | Options::ENABLE_SMART_PUNCTUATION;

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(tag) => {
                stack.push(style.clone());
                match tag {
                    Tag::Strong => style.bold = true,
                    Tag::Emphasis => style.italic = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::Link { dest_url, .. } => {
                        style.link = Some(SharedString::from(dest_url.to_string()));
                    }
                    _ => {}
                }
            }
            Event::End(_) => {
                style = stack.pop().unwrap_or_default();
            }
            Event::Text(text) => {
                builder.append(&text, &style);
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                handle_inline_html_token(&html, &mut style, &mut in_comment, &mut builder);
            }
            Event::Code(text) => {
                let mut code = style.clone();
                code.code = true;
                builder.append(&text, &code);
            }
            Event::InlineMath(latex) | Event::DisplayMath(latex) => {
                let mut math_style = style.clone();
                math_style.math = true;
                let formatted = format_inline_math(&latex);
                builder.append(&formatted, &math_style);
            }
            Event::SoftBreak => builder.append(" ", &style),
            Event::HardBreak => builder.append("\n", &style),
            _ => {}
        }
    }
    builder.finish()
}

// Legacy inline parser retained so unit tests in `inline::tests` keep 100% behavioral parity.
#[cfg(test)]
#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    strike: bool,
    link: Option<String>,
}

#[cfg(test)]
#[derive(Default, Debug)]
struct Inline {
    text: String,
    spans: Vec<(Range<usize>, Style)>,
}

#[cfg(test)]
impl Inline {
    fn append(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if let Some((range, previous)) = self.spans.last_mut()
            && previous == style
        {
            range.end = self.text.len();
        } else {
            self.spans.push((start..self.text.len(), style.clone()));
        }
    }

    fn parse(source: &str) -> Self {
        let mut result = Self::default();
        let mut style = Style::default();
        let mut stack = Vec::new();
        for event in Parser::new_ext(source, Options::ENABLE_STRIKETHROUGH) {
            match event {
                Event::Start(tag) => {
                    stack.push(style.clone());
                    match tag {
                        Tag::Strong => style.bold = true,
                        Tag::Emphasis => style.italic = true,
                        Tag::Strikethrough => style.strike = true,
                        Tag::Link { dest_url, .. } => style.link = Some(dest_url.to_string()),
                        _ => {}
                    }
                }
                Event::End(_) => {
                    style = stack.pop().unwrap_or_default();
                }
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                    result.append(&text, &style);
                }
                Event::Code(text) => {
                    let mut code = style.clone();
                    code.code = true;
                    result.append(&text, &code);
                }
                Event::SoftBreak => result.append(" ", &style),
                Event::HardBreak => result.append("\n", &style),
                _ => {}
            }
        }
        result
    }
}

/// Shared link-navigation callbacks passed down from `MarkdownView`.
#[derive(Clone, Default)]
pub struct InlineLinkHandlers {
    /// Custom link click interceptor (`(url, window, cx)`).
    pub on_link_click: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
    /// Intra-document `#slug` scroll jump handler (`(slug, window, cx)`).
    pub on_anchor_jump: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
    /// Accent color used for links when available.
    pub link_color: Option<Rgba>,
}

impl InlineLinkHandlers {
    fn activate(&self, url: &str, window: &mut Window, cx: &mut App) {
        if !is_navigable_link(url) {
            return;
        }
        if let Some(slug) = url.strip_prefix('#') {
            if let Some(jump) = &self.on_anchor_jump {
                jump(slug, window, cx);
            }
            if let Some(cb) = &self.on_link_click {
                cb(url, window, cx);
            }
            return;
        }
        if let Some(cb) = &self.on_link_click {
            cb(url, window, cx);
        } else if openable(url) {
            cx.open_url(url);
        }
    }
}

struct UrlTooltipPopup {
    url: SharedString,
}

impl gpui::Render for UrlTooltipPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        Tooltip::new(self.url.clone()).build_with_theme(&theme)
    }
}

/// Zero-reparse GPUI element rendering pre-parsed [`InlineRuns`].
#[derive(IntoElement)]
pub struct InlineRunsView {
    id: ElementId,
    runs: InlineRuns,
    theme: MarkdownTheme,
    handlers: InlineLinkHandlers,
}

impl InlineRunsView {
    /// Construct a view for pre-parsed [`InlineRuns`].
    pub fn new(
        id: ElementId,
        runs: InlineRuns,
        theme: MarkdownTheme,
        handlers: InlineLinkHandlers,
    ) -> Self {
        Self {
            id,
            runs,
            theme,
            handlers,
        }
    }
}

impl RenderOnce for InlineRunsView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let link_fg = self
            .handlers
            .link_color
            .unwrap_or_else(|| cx.theme().accent);
        let kbd_bg = cx.theme().surface_hover;

        let mut highlights = Vec::with_capacity(self.runs.spans.len());
        let mut fonts = Vec::new();
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut urls: Vec<SharedString> = Vec::new();

        for (range, style) in self.runs.spans.iter() {
            if range.is_empty() || range.end > self.runs.text.len() {
                continue;
            }
            let mut highlight = HighlightStyle {
                font_weight: (style.bold || style.kbd).then_some(FontWeight::BOLD),
                font_style: (style.italic || (style.math && !style.code))
                    .then_some(FontStyle::Italic),
                ..Default::default()
            };

            if style.code {
                highlight.background_color = Some(self.theme.code_background.into());
                highlight.color = Some(self.theme.code_text.into());
                fonts.push((range.clone(), self.theme.code_font_family.clone()));
            } else if style.kbd {
                highlight.background_color = Some(kbd_bg.into());
                highlight.color = Some(self.theme.heading.into());
                fonts.push((range.clone(), self.theme.code_font_family.clone()));
            } else if style.math {
                highlight.color = Some(self.theme.heading.into());
            } else if style.superscript {
                highlight.color = Some(link_fg.into());
                highlight.font_weight = Some(FontWeight::MEDIUM);
            }

            if style.strike {
                highlight.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: None,
                });
            }

            if let Some(url) = style.link.as_ref().filter(|u| is_navigable_link(u)) {
                if !style.code && !style.kbd {
                    highlight.color = Some(link_fg.into());
                }
                highlight.underline = Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(link_fg.into()),
                    wavy: false,
                });
                if urls.last() == Some(url)
                    && ranges.last().is_some_and(|last| last.end == range.start)
                {
                    ranges.last_mut().expect("link range exists").end = range.end;
                } else {
                    ranges.push(range.clone());
                    urls.push(url.clone());
                }
            }

            highlights.push((range.clone(), highlight));
        }

        let mut container = div().id(self.id.clone()).min_w_0();
        if urls.is_empty() {
            return container.child(
                StyledText::new(self.runs.text)
                    .with_highlights(highlights)
                    .with_font_family_overrides(fonts),
            );
        }

        // One tab stop per inline block. Arrows cycle links; Enter opens the selected destination.
        let state = window.use_keyed_state((self.id.clone(), "links"), cx, |_, cx| {
            (cx.focus_handle(), 0usize)
        });
        let focus = state.read(cx).0.clone().tab_stop(true);
        state.update(cx, |s, _| s.1 = s.1.min(urls.len() - 1));
        let selected = state.read(cx).1;

        for (range, highlight) in &mut highlights {
            if range.start < ranges[selected].end
                && range.end > ranges[selected].start
                && let Some(underline) = &mut highlight.underline
            {
                underline.thickness = px(2.0);
            }
        }

        let label = format!(
            "{}: {}. Left and right choose a link; Enter opens it.",
            &self.runs.text[ranges[selected].clone()],
            urls[selected]
        );
        let accessible_url = urls[selected].clone();
        let a11y_handlers = self.handlers.clone();
        container =
            apply_native_accessibility(container, label, &AriaProps::with_role(AriaRole::Link))
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                    a11y_handlers.activate(&accessible_url, window, cx);
                });

        // Hover URL tooltip preview showing the active/hovered destination URL
        let tooltip_url = urls[selected].clone();
        container = container
            .tooltip_show_delay(Duration::from_millis(250))
            .hoverable_tooltip(move |_window, cx| {
                let url = tooltip_url.clone();
                cx.new(|_| UrlTooltipPopup { url }).into()
            });

        let text = StyledText::new(self.runs.text)
            .with_highlights(highlights)
            .with_font_family_overrides(fonts);

        let keyboard_urls = urls.clone();
        let key_handlers = self.handlers.clone();
        container = container
            .track_focus_element(&focus)
            .on_key_down(move |event, window, cx| {
                match event.keystroke.key.as_str() {
                    "tab" => {
                        if event.keystroke.modifiers.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                    }
                    "left" | "up" => {
                        state.update(cx, |s, _| {
                            s.1 = (s.1 + keyboard_urls.len() - 1) % keyboard_urls.len();
                        });
                    }
                    "right" | "down" => {
                        state.update(cx, |s, _| {
                            s.1 = (s.1 + 1) % keyboard_urls.len();
                        });
                    }
                    "enter" => {
                        let target = keyboard_urls[state.read(cx).1].clone();
                        key_handlers.activate(&target, window, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
                window.refresh();
            });

        let click_handlers = self.handlers;
        container.child(
            InteractiveText::new((self.id, "text"), text).on_click(
                ranges,
                move |index, window, cx| {
                    click_handlers.activate(&urls[index], window, cx);
                },
            ),
        )
    }
}

/// Legacy string-based inline wrapper preserved for [`super::Markdown::build_with_theme_and_design`].
#[derive(IntoElement)]
pub(super) struct InlineMarkdown {
    id: ElementId,
    source: String,
    theme: MarkdownTheme,
}

impl InlineMarkdown {
    pub(super) fn new(id: ElementId, source: String, theme: MarkdownTheme) -> Self {
        Self { id, source, theme }
    }
}

impl RenderOnce for InlineMarkdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let runs = parse_inline_runs(&self.source);
        InlineRunsView::new(self.id, runs, self.theme, InlineLinkHandlers::default())
            .render(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn keyboard_links_cycle_without_opening_until_enter(cx: &mut gpui::TestAppContext) {
        struct Document;
        impl gpui::Render for Document {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div().size_full().child(super::super::Markdown::new("link-test", "[First](https://example.com/first) and [**second**](https://example.com/second)"))
            }
        }
        let window = cx.add_window(|_, _| Document);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.update(Window::focus_next);
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        assert_eq!(cx.opened_url(), None);
        cx.simulate_keystrokes("enter");
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://example.com/second")
        );
        cx.simulate_keystrokes("left enter");
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://example.com/first")
        );
    }

    #[test]
    fn nested_emphasis_code_escapes_and_unicode_keep_correct_ranges() {
        let parsed = Inline::parse(r"Café **bold _both_** and `a_b` plus \*literal\*.");
        assert_eq!(parsed.text, "Café bold both and a_b plus *literal*.");
        assert!(
            parsed
                .spans
                .iter()
                .any(|(range, style)| &parsed.text[range.clone()] == "both"
                    && style.bold
                    && style.italic)
        );
        assert!(
            parsed
                .spans
                .iter()
                .any(|(range, style)| &parsed.text[range.clone()] == "a_b"
                    && style.code
                    && !style.italic)
        );
        assert!(
            parsed
                .spans
                .iter()
                .all(|(range, _)| parsed.text.is_char_boundary(range.start)
                    && parsed.text.is_char_boundary(range.end))
        );
    }

    #[test]
    fn links_and_incomplete_streamed_markup_preserve_visible_text() {
        let parsed = Inline::parse("[**guide**](https://example.com/a_(b)) and **unfinished");
        assert_eq!(parsed.text, "guide and **unfinished");
        assert!(parsed.spans[0].1.bold);
        assert_eq!(
            parsed.spans[0].1.link.as_deref(),
            Some("https://example.com/a_(b)")
        );
        assert!(!openable("javascript:alert(1)"));
        assert!(!openable("file:///tmp/file"));
        assert!(openable("https://example.com"));
    }
}
