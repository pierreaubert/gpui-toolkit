//! Syntax-highlighted fenced code blocks with language badge, Copy button, and line numbers.

use super::MarkdownTheme;
use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, apply_native_accessibility,
};
use crate::syntax::{LineState, LineStateLexer, SyntaxLanguage, SyntaxTheme};
use gpui::prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled};
use gpui::{
    App, ClipboardItem, ElementId, FontWeight, HighlightStyle, MouseButton, Rgba, SharedString,
    Stateful, StyledText, Window, div, px,
};
use std::ops::Range;

/// Tokenize a multi-line code snippet via [`LineStateLexer`] into global UTF-8 byte
/// `(Range<usize>, HighlightStyle)` runs suitable for [`StyledText::with_highlights`].
pub fn highlight_code_spans(
    language: SyntaxLanguage,
    code: &str,
    syntax_theme: &SyntaxTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if code.is_empty() || language == SyntaxLanguage::PlainText {
        return Vec::new();
    }
    let mut highlights = Vec::new();
    let mut state = LineState::NORMAL;
    let mut byte_offset = 0usize;

    for raw_line in code.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let (next_state, line_runs) =
            LineStateLexer::highlights_for_line(language, state, line, syntax_theme);
        for (range, style) in line_runs {
            let global_start = byte_offset + range.start;
            let global_end = byte_offset + range.end;
            if global_start < global_end && global_end <= code.len() {
                highlights.push((global_start..global_end, style));
            }
        }
        state = next_state;
        byte_offset = byte_offset.saturating_add(raw_line.len() + 1);
    }

    highlights
}

/// Resolve the human-readable language badge label from `SyntaxLanguage` and raw fence info.
pub fn resolve_fence_label(language: SyntaxLanguage, info: Option<&str>) -> SharedString {
    if language != SyntaxLanguage::PlainText {
        return SharedString::from(language.display_name());
    }
    if let Some(raw) = info {
        let token = raw
            .trim()
            .split(|c: char| c.is_whitespace() || c == ',')
            .next()
            .unwrap_or("")
            .trim();
        if !token.is_empty() {
            return SharedString::from(token.to_string());
        }
    }
    SharedString::from(SyntaxLanguage::PlainText.display_name())
}

/// Render a syntax-highlighted fenced code block with header bar, Copy button,
/// optional line-number gutter, and horizontal scrolling.
#[allow(clippy::too_many_arguments)]
pub fn render_code_block(
    id: ElementId,
    info: Option<&SharedString>,
    language: SyntaxLanguage,
    code: &SharedString,
    show_line_numbers: bool,
    theme: &MarkdownTheme,
    syntax_theme: &SyntaxTheme,
    border_color: Rgba,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let badge_label = resolve_fence_label(language, info.map(SharedString::as_ref));

    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: format!("{badge_label} code block").into(),
        props: AriaProps::with_role(AriaRole::Code),
    });

    let copied_state = window.use_keyed_state((id.clone(), "code-copied"), cx, |_, _| false);
    let is_copied = *copied_state.read(cx);

    let copy_btn_id = ElementId::from((id.clone(), "copy-btn"));
    let code_for_click = code.to_string();
    let code_for_a11y = code.to_string();
    let copied_for_a11y = copied_state.clone();

    let copy_button = apply_native_accessibility(
        div()
            .id(copy_btn_id)
            .px_2()
            .py_0p5()
            .rounded(px(4.0))
            .cursor_pointer()
            .text_xs()
            .text_color(theme.body)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(code_for_click.clone()));
                copied_state.update(cx, |v, _| *v = true);
                window.refresh();
            })
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(code_for_a11y.clone()));
                copied_for_a11y.update(cx, |v, _| *v = true);
                window.refresh();
            })
            .child(if is_copied { "Copied ✓" } else { "Copy" }),
        "Copy code",
        &AriaProps::with_role(AriaRole::Button),
    );

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .px_3()
        .py_1p5()
        .border_b_1()
        .border_color(border_color)
        .text_xs()
        .text_color(theme.quote)
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(badge_label.clone()),
        )
        .child(copy_button);

    let highlights = highlight_code_spans(language, code.as_ref(), syntax_theme);
    let styled_code = StyledText::new(code.clone()).with_highlights(highlights);

    let scroll_id = ElementId::from((id.clone(), "code-scroll"));
    let mut body_row = div()
        .id(scroll_id)
        .w_full()
        .overflow_x_scroll()
        .px_3()
        .py_2()
        .font_family(theme.code_font_family.clone())
        .text_color(if language == SyntaxLanguage::PlainText {
            theme.code_text
        } else {
            syntax_theme.plain
        })
        .flex()
        .flex_row()
        .gap_3();

    if show_line_numbers {
        let line_count = code.split('\n').count().max(1);
        let mut nums = String::with_capacity(line_count * 4);
        for line_no in 1..=line_count {
            if line_no > 1 {
                nums.push('\n');
            }
            nums.push_str(&line_no.to_string());
        }
        body_row = body_row.child(
            div()
                .text_right()
                .text_color(theme.quote)
                .pr_2()
                .border_r_1()
                .border_color(border_color)
                .child(nums),
        );
    }

    body_row = body_row.child(div().whitespace_nowrap().child(styled_code));

    apply_native_accessibility(
        div()
            .id(id)
            .w_full()
            .rounded(px(6.0))
            .border_1()
            .border_color(border_color)
            .bg(theme.code_background)
            .flex()
            .flex_col()
            .child(header)
            .child(body_row),
        format!("{badge_label} code block"),
        &AriaProps::with_role(AriaRole::Code),
    )
}
