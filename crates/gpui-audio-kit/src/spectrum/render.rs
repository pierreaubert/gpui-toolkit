use super::spectrum_axis_theme::SpectrumAxisTheme;
use super::spectrum_db_axis_labels;
use super::spectrum_frequency_axis_labels;
use super::spectrum_zoom_safe_db_axis_labels;
use gpui::prelude::*;
use gpui::*;

/// Render a horizontal logarithmic frequency axis.
pub fn render_spectrum_frequency_axis(
    min_freq: f32,
    max_freq: f32,
    theme: SpectrumAxisTheme,
) -> impl IntoElement {
    let freq_labels = spectrum_frequency_axis_labels(min_freq, max_freq);
    let text_color = theme.text_color;
    let text_size = theme.text_size;
    let axis_height = theme.frequency_axis_height;
    let label_offset_x = theme.frequency_label_offset_x;

    let tick_color = theme.tick_color;
    div()
        .w_full()
        .h(px(axis_height))
        .relative()
        .children(freq_labels.iter().map(move |label| {
            div()
                .absolute()
                .left(relative(label.position))
                .top_0()
                .w(px(1.0))
                .h(px(6.0))
                .bg(tick_color)
        }))
        .children(freq_labels.iter().map(move |label| {
            let is_first = label.position <= 0.02;
            let is_last = label.position >= 0.98;
            let node = div()
                .absolute()
                .top(px(7.0))
                .text_size(text_size)
                .text_color(text_color)
                .whitespace_nowrap();
            let node = if is_last {
                node.right_0()
            } else if is_first {
                node.left(relative(label.position))
            } else {
                node.left(relative(label.position))
                    .ml(px(label_offset_x))
            };
            node.child(label.label.clone())
        }))
}

/// Render a vertical dB axis for spectrum displays.
pub fn render_spectrum_db_axis(theme: SpectrumAxisTheme) -> impl IntoElement {
    let text_color = theme.text_color;
    let tick_color = theme.tick_color;
    let text_size = theme.text_size;
    let axis_width = theme.db_axis_width;
    let padding_right = theme.db_axis_padding_right;
    let label_offset_y = theme.db_label_offset_y;
    let labels = if theme.show_headroom_ceiling {
        spectrum_zoom_safe_db_axis_labels()
    } else {
        spectrum_db_axis_labels()
    };

    div()
        .w(px(axis_width))
        .h_full()
        .flex()
        .flex_col()
        .relative()
        .children(labels.iter().map(move |label| {
            div()
                .absolute()
                .top(relative(label.position))
                .right_0()
                .w(px(6.0))
                .h(px(1.0))
                .bg(tick_color)
        }))
        .children(labels.iter().map(move |label| {
            div()
                .absolute()
                .top(relative(label.position))
                .right_0()
                .text_size(text_size)
                .text_color(text_color)
                .pr(padding_right)
                .whitespace_nowrap()
                .child(div().mt(px(label_offset_y)).child(label.label))
        }))
}

/// Render a vertical dB axis configured for accessible text scaling (`>= 64px`
/// axis width and non-overlapping `+3 / -20 / -40 / -60` ticks).
pub fn render_spectrum_db_axis_zoom_safe(theme: SpectrumAxisTheme) -> impl IntoElement {
    render_spectrum_db_axis(theme.zoom_safe())
}
