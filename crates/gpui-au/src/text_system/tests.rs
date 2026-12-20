use super::*;
use font_kit::source::SystemSource;
use gpui::{DevicePixels, FontRun, GlyphId, point, px, size};

fn empty_state() -> AuTextSystemState {
    AuTextSystemState {
        instance_id: next_text_system_instance_id(),
        memory_source: MemSource::empty(),
        system_source: SystemSource::new(),
        fonts: Vec::new(),
        font_selections: HashMap::default(),
        font_ids_by_postscript_name: HashMap::default(),
        font_ids_by_font_key: HashMap::default(),
        postscript_names_by_font_id: HashMap::default(),
        is_emoji: Vec::new(),
        layout_cache: Default::default(),
    }
}

fn load_system_family(state: &mut AuTextSystemState, family: &str) -> Option<FontId> {
    state
        .load_family(family, &Default::default(), None)
        .ok()
        .and_then(|ids| ids.first().copied())
}

#[test]
fn test_is_emoji_caches_bool() {
    let mut state = empty_state();
    assert!(!state.is_emoji(FontId(0)));

    if let Some(regular_id) = load_system_family(&mut state, "Helvetica") {
        assert!(!state.is_emoji(regular_id));
    }

    if let Some(emoji_id) = load_system_family(&mut state, "AppleColorEmoji") {
        assert!(state.is_emoji(emoji_id));
    }
}

#[test]
fn test_rasterize_glyph_empty_bounds_errors() {
    let state = empty_state();
    let params = gpui::RenderGlyphParams {
        font_id: FontId(0),
        glyph_id: GlyphId(0),
        font_size: px(12.0),
        subpixel_variant: point(0, 0),
        scale_factor: 1.0,
        is_emoji: false,
        subpixel_rendering: false,
        dilation: 0,
    };
    let bounds = Bounds {
        origin: point(DevicePixels(0), DevicePixels(0)),
        size: size(DevicePixels(0), DevicePixels(0)),
    };
    state.rasterize_glyph(&params, bounds).unwrap_err();
}

#[test]
fn test_layout_line_empty_text() {
    let mut state = empty_state();
    let layout = state.layout_line("", px(12.0), &[]);
    assert_eq!(layout.width, px(0.0));
    assert_eq!(layout.len, 0);
}

#[test]
fn test_layout_line_repeated_text_is_consistent() {
    let mut state = empty_state();
    let Some(font_id) = load_system_family(&mut state, ".AppleSystemUIFont") else {
        // System font may not be available in all test environments.
        return;
    };
    let text = "hello";
    let runs = [FontRun {
        font_id,
        len: text.len(),
    }];
    let layout1 = state.layout_line(text, px(12.0), &runs);
    let layout2 = state.layout_line(text, px(12.0), &runs);
    assert_eq!(layout1.width, layout2.width);
    assert_eq!(layout1.len, layout2.len);
}

#[test]
fn test_string_index_converter_rewind() {
    let mut converter = StringIndexConverter::new("aéb");
    converter.advance_to_utf16_ix(2);
    assert_eq!(converter.utf8_ix, 3);
    assert_eq!(converter.utf16_ix, 2);
    converter.rewind_to_utf16_ix(1);
    assert_eq!(converter.utf8_ix, 1);
    assert_eq!(converter.utf16_ix, 1);

    // Surrogate-pair + RTL backward walk without resetting to index 0.
    let mut rtl = StringIndexConverter::new("שלום😀world");
    rtl.advance_to_utf16_ix(11);
    assert_eq!(rtl.utf8_ix, "שלום😀world".len());
    rtl.rewind_to_utf16_ix(6); // right after '😀' (4 Hebrew chars = 4 utf16 + emoji = 2 utf16)
    assert_eq!(rtl.utf8_ix, "שלום😀".len());
    assert_eq!(rtl.utf16_ix, 6);
    rtl.rewind_to_utf16_ix(4); // right before '😀'
    assert_eq!(rtl.utf8_ix, "שלום".len());
    assert_eq!(rtl.utf16_ix, 4);

    // ASCII O(1) fast path forward + backward.
    let mut ascii = StringIndexConverter::new("0123456789");
    ascii.advance_to_utf16_ix(8);
    assert_eq!((ascii.utf8_ix, ascii.utf16_ix), (8, 8));
    ascii.rewind_to_utf16_ix(3);
    assert_eq!((ascii.utf8_ix, ascii.utf16_ix), (3, 3));
}

#[test]
fn test_layout_line_uses_cache_for_repeated_calls() {
    let mut state = empty_state();
    let Some(font_id) = load_system_family(&mut state, ".AppleSystemUIFont") else {
        // System font may not be available in all test environments.
        return;
    };
    let text = "cache me";
    let runs = [FontRun {
        font_id,
        len: text.len(),
    }];

    let layout1 = state.layout_line(text, px(12.0), &runs);
    let cached_count_after_first = state.layout_cache.len();

    let layout2 = state.layout_line(text, px(12.0), &runs);
    let cached_count_after_second = state.layout_cache.len();

    assert_eq!(layout1.width, layout2.width);
    assert_eq!(layout1.len, layout2.len);
    assert_eq!(layout1.runs.len(), layout2.runs.len());
    assert!(
        cached_count_after_first > 0,
        "first layout should populate the cache"
    );
    assert_eq!(
        cached_count_after_first, cached_count_after_second,
        "second layout should reuse the cached entry"
    );
}

#[test]
fn layout_cache_is_bounded() {
    let mut state = empty_state();
    let Some(font_id) = load_system_family(&mut state, ".AppleSystemUIFont") else {
        return;
    };

    for index in 0..1_025 {
        let text = format!("layout cache entry {index}");
        let runs = [FontRun {
            font_id,
            len: text.len(),
        }];
        state.layout_line(&text, px(12.0), &runs);
    }

    // 2-generation rotation bounds total entries to `<= 1_024` (`2 * 512`)
    // without wiping the entire working set on rollover: recent entries from
    // the previous generation remain cached across the swap!
    assert!(state.layout_cache.len() <= 1_024);
    assert_eq!(state.layout_cache.len(), 513);
    let recent_text = "layout cache entry 1023";
    let recent_runs = [FontRun {
        font_id,
        len: recent_text.len(),
    }];
    assert!(
        state
            .cached_layout_line(recent_text, px(12.0), &recent_runs)
            .is_some(),
        "recent entries must survive generation swap without a full cache cliff"
    );
}

#[test]
fn rasterize_glyph_reuses_caller_buffer() {
    let mut state = empty_state();
    let font_id = load_system_family(&mut state, ".AppleSystemUIFont")
        .expect("system font should be available");
    let glyph_id = state
        .glyph_for_char(font_id, 'A')
        .expect("glyph should exist");
    let params = gpui::RenderGlyphParams {
        font_id,
        glyph_id,
        font_size: px(24.0),
        subpixel_variant: point(0, 0),
        scale_factor: 1.0,
        is_emoji: false,
        subpixel_rendering: false,
        dilation: 0,
    };
    let bounds = state.raster_bounds(&params).expect("bounds");

    let mut bitmap = Vec::new();
    let size1 = state
        .rasterize_glyph_into(&params, bounds, &mut bitmap)
        .expect("rasterize");
    let capacity = bitmap.capacity();
    let allocation = bitmap.as_ptr();
    assert_eq!(
        bitmap.capacity(),
        capacity,
        "first rasterization should preserve caller-buffer capacity"
    );

    let size2 = state
        .rasterize_glyph_into(&params, bounds, &mut bitmap)
        .expect("rasterize again");
    assert_eq!(size1, size2);
    assert_eq!(
        bitmap.as_ptr(),
        allocation,
        "second rasterization should reuse the caller-buffer allocation"
    );
}

#[test]
fn glyph_font_cache_isolates_distinct_text_system_instances() {
    let mut first = empty_state();
    let mut second = empty_state();
    let Some(first_id) = load_system_family(&mut first, "Helvetica") else {
        return;
    };
    let Some(second_id) = load_system_family(&mut second, "Courier") else {
        return;
    };
    assert_eq!(first_id, FontId(0));
    assert_eq!(second_id, FontId(0));

    let first_ct = first.glyph_font(first_id, px(14.0));
    let second_ct = second.glyph_font(second_id, px(14.0));
    assert_ne!(
        first_ct.postscript_name(),
        second_ct.postscript_name(),
        "distinct AuTextSystem instances must not collide on FontId(0) in GLYPH_FONT_CACHE"
    );

    let first_instance_id = first.instance_id;
    drop(first);
    let has_dropped_entries = GLYPH_FONT_CACHE.with(|cache| {
        let cache = cache.borrow();
        cache
            .current
            .keys()
            .chain(cache.previous.keys())
            .any(|&(inst, _, _)| inst == first_instance_id)
    });
    assert!(
        !has_dropped_entries,
        "dropping AuTextSystemState must evict its thread-local GLYPH_FONT_CACHE entries"
    );
}
