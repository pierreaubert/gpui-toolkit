#![cfg(target_family = "wasm")]

//! Browser-runner smoke tests for the pure measurement/layout core.
//! Plain `#[test]` unit tests do not execute under
//! wasm-bindgen-test-runner, so these pin the headline behaviors of the
//! native suite (empty input, fit, wrap, cache widths) on wasm itself.

use gpui_pretext::{
    EngineProfile, MeasureCache, PrepareOptions, TextMeasure, layout, prepare,
};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

/// Deterministic fake-canvas measure, same model as the native
/// integration suite (space 0.33x, punctuation 0.4x, regular 0.6x).
struct FakeMeasure {
    font_size: f64,
}

impl TextMeasure for FakeMeasure {
    fn measure_width(&self, text: &str) -> f64 {
        let mut width = 0.0;
        for ch in text.chars() {
            width += match ch {
                ' ' => 0.33 * self.font_size,
                '\t' => 1.32 * self.font_size,
                '.' | ',' | '!' | '?' | ':' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"'
                | '\'' | '-' => 0.4 * self.font_size,
                _ => 0.6 * self.font_size,
            };
        }
        width
    }
}

#[wasm_bindgen_test]
fn empty_and_single_word_layout() {
    let measure = FakeMeasure { font_size: 16.0 };
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();

    let result = layout(&prepare("", &measure, &profile, &options), 300.0, 20.0, &profile);
    assert_eq!(result.line_count, 0);
    assert_eq!(result.height, 0.0);

    // "hello" = 5 * 0.6 * 16 = 48px
    let result = layout(
        &prepare("hello", &measure, &profile, &options),
        300.0,
        20.0,
        &profile,
    );
    assert_eq!(result.line_count, 1);
    assert_eq!(result.height, 20.0);
}

#[wasm_bindgen_test]
fn two_words_wrap_below_their_combined_width() {
    let measure = FakeMeasure { font_size: 16.0 };
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();

    // "hello world" = 48 + 5.28 + 48 = 101.28px
    let prepared = prepare("hello world", &measure, &profile, &options);
    assert_eq!(layout(&prepared, 200.0, 20.0, &profile).line_count, 1);
    assert_eq!(layout(&prepared, 80.0, 20.0, &profile).line_count, 2);
}

#[wasm_bindgen_test]
fn measure_cache_reports_grapheme_prefix_widths() {
    let measure = FakeMeasure { font_size: 10.0 };
    let mut cache = MeasureCache::new();
    let prefixes = cache
        .get_grapheme_prefix_widths("ab", &measure)
        .expect("prefix widths");
    assert_eq!(prefixes.as_ref(), &[6.0, 12.0]);
}
