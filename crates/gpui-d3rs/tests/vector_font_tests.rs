//! CPU-side tests for the Hershey vector font metrics.
//!
//! The `text` module is excluded from lib test builds (`not(test)` in
//! lib.rs, a debug-SIGBUS workaround), so these live in an integration
//! test against the public API. Glyph stroke data itself is private;
//! what is pinned here is the observable measurement contract the
//! layout code depends on: per-glyph advance widths from the table,
//! the unknown-glyph fallback, additivity, and size linearity.

#![cfg(feature = "gpui")]

use d3rs::text::vector_font::{VectorFontConfig, measure_text_width};
use gpui::hsla;
use std::f32::consts::FRAC_PI_2;

// At font size 21 the Hershey scale is exactly 1, so measured widths
// are raw advance units from the table.
const UNIT: f32 = 21.0;

#[test]
fn known_glyph_widths_come_from_the_table() {
    assert_eq!(measure_text_width("A", UNIT), 18.0);
    assert_eq!(measure_text_width("!", UNIT), 10.0);
    assert_eq!(measure_text_width("#", UNIT), 21.0);
    assert_eq!(measure_text_width("%", UNIT), 24.0);
    assert_eq!(measure_text_width("+", UNIT), 26.0);
    assert_eq!(measure_text_width(" ", UNIT), 16.0);
}

#[test]
fn unknown_glyphs_fall_back_to_space_width() {
    assert_eq!(measure_text_width("€", UNIT), 16.0);
    assert_eq!(measure_text_width("\u{1F600}", UNIT), 16.0);
}

#[test]
fn width_is_additive_and_scales_linearly() {
    assert_eq!(measure_text_width("", UNIT), 0.0);
    assert_eq!(
        measure_text_width("A!", UNIT),
        measure_text_width("A", UNIT) + measure_text_width("!", UNIT)
    );
    let text = "Spin 1.5 kHz";
    assert_eq!(
        measure_text_width(text, 42.0),
        measure_text_width(text, UNIT) * 2.0
    );
    assert_eq!(measure_text_width(text, 0.0), 0.0);
}

#[test]
fn config_constructors_set_orientation() {
    let color = hsla(0.0, 0.0, 0.5, 1.0);
    assert_eq!(VectorFontConfig::horizontal(14.0, color).rotation, 0.0);
    assert_eq!(
        VectorFontConfig::vertical_bottom_to_top(14.0, color).rotation,
        -FRAC_PI_2
    );
    assert_eq!(VectorFontConfig::default().font_size, 12.0);
}
