use super::glyph_text_config::GlyphTextConfig;
use super::paint::cached_chart_text_layout;
use super::types::HorizontalTextAnchor;
use super::types::VerticalTextAnchor;
use gpui::prelude::*;
use gpui::{Hsla, IntoElement, Styled, TransformationMatrix, canvas, div, px};

pub fn render_glyph_text(text: &str, config: &GlyphTextConfig) -> impl IntoElement {
    render_glyph_text_anchored(
        text,
        config,
        HorizontalTextAnchor::Start,
        VerticalTextAnchor::Top,
    )
}

pub fn render_glyph_text_anchored(
    text: &str,
    config: &GlyphTextConfig,
    horizontal_anchor: HorizontalTextAnchor,
    vertical_anchor: VerticalTextAnchor,
) -> impl IntoElement {
    let layout = cached_chart_text_layout(text, config, horizontal_anchor, vertical_anchor);
    let width = layout.width.max(1.0);
    let height = layout.height.max(1.0);
    let anchor = layout.anchor;
    let color = config.color;

    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .ml(px(-anchor[0]))
        .mt(px(-anchor[1]))
        .child(
            canvas(
                move |_bounds, _window, _cx| (),
                move |bounds, (), window, cx| {
                    let _ = window.paint_svg(
                        bounds,
                        layout.cache_key.clone(),
                        Some(layout.svg.as_bytes()),
                        TransformationMatrix::unit(),
                        Hsla::from(color),
                        cx,
                    );
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .w(px(width))
            .h(px(height)),
        )
}
