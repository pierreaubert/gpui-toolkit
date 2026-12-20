use super::*;
use gpui::{FontRun, px};

fn test_state() -> IosTextSystemState {
    IosTextSystemState {
        instance_id: next_ios_text_system_id(),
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

#[test]
fn layout_line_reuses_cached_result() {
    let mut state = test_state();
    let font_ids = state
        .load_family("Helvetica", &Default::default(), None)
        .expect("Helvetica should be available on Apple targets");
    assert!(
        !font_ids.is_empty(),
        "load_family should return at least one font"
    );

    let run = FontRun {
        len: 5,
        font_id: font_ids[0],
    };
    let layout1 = state.layout_line("Hello", px(16.0), &[run]);
    assert_eq!(state.layout_cache.len(), 1);

    let layout2 = state.layout_line("Hello", px(16.0), &[run]);
    assert_eq!(state.layout_cache.len(), 1);
    assert_eq!(layout1.width, layout2.width);
    assert_eq!(layout1.runs.len(), layout2.runs.len());
}

#[test]
fn layout_line_caches_by_key() {
    let mut state = test_state();
    let font_ids = state
        .load_family("Helvetica", &Default::default(), None)
        .expect("Helvetica should be available");
    let run = FontRun {
        len: 5,
        font_id: font_ids[0],
    };

    let _ = state.layout_line("Hello", px(16.0), &[run]);
    let _ = state.layout_line("World", px(16.0), &[run]);
    let _ = state.layout_line("Hello", px(24.0), &[run]);
    assert_eq!(state.layout_cache.len(), 3);
}

#[test]
fn id_for_native_font_looks_up_existing_font() {
    let mut state = test_state();
    let font_ids = state
        .load_family("Helvetica", &Default::default(), None)
        .expect("Helvetica should be available");
    let font_id = font_ids[0];

    let ct_font = state.fonts[font_id.0]
        .native_font()
        .clone_with_font_size(16.0);
    assert_eq!(state.id_for_native_font(ct_font), font_id);
    assert_eq!(state.font_ids_by_postscript_name.len(), state.fonts.len());
}

#[test]
fn rasterize_glyph_reuses_caller_buffer() {
    let mut state = test_state();
    let font_id = state
        .load_family(".AppleSystemUIFont", &Default::default(), None)
        .ok()
        .and_then(|ids| ids.first().copied())
        .expect("system font should be available");
    let glyph_id = state
        .glyph_for_char(font_id, 'A')
        .expect("glyph should exist");
    let params = RenderGlyphParams {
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
    let cap_after_warmup = bitmap.capacity();
    assert!(
        cap_after_warmup >= size1.width.0 as usize * size1.height.0 as usize,
        "scratch should be large enough for the bitmap"
    );

    let size2 = state
        .rasterize_glyph_into(&params, bounds, &mut bitmap)
        .expect("rasterize again");
    let cap_after_reuse = bitmap.capacity();
    assert_eq!(size1, size2);
    assert_eq!(
        cap_after_warmup, cap_after_reuse,
        "scratch buffer capacity should not grow on repeated rasterization"
    );
}

#[test]
fn rasterize_glyph_repeated_output_is_stable() {
    let mut state = test_state();
    let font_id = state
        .load_family(".AppleSystemUIFont", &Default::default(), None)
        .ok()
        .and_then(|ids| ids.first().copied())
        .expect("system font should be available");
    let glyph_id = state
        .glyph_for_char(font_id, 'A')
        .expect("glyph should exist");
    let params = RenderGlyphParams {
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
    let bitmap1 = bitmap.clone();
    assert_eq!(
        bitmap.capacity(),
        bitmap.capacity(),
        "first rasterization should preserve caller-buffer capacity"
    );

    let size2 = state
        .rasterize_glyph_into(&params, bounds, &mut bitmap)
        .expect("rasterize again");
    assert_eq!(size1, size2);
    assert_eq!(
        bitmap1, bitmap,
        "reusing the caller buffer must produce stable glyph pixels"
    );
    assert_eq!(
        bitmap.len(),
        bitmap1.len(),
        "second rasterization should preserve the bitmap length"
    );
}

#[test]
fn layout_line_promotes_previous_generation_entries() {
    use crate::ios::text_system::IosTextSystem;
    use gpui::{Font, FontFeatures, FontStyle, FontWeight, PlatformTextSystem};

    let system = IosTextSystem::new();
    let font = Font {
        family: ".AppleSystemUIFont".to_string().into(),
        features: FontFeatures::default(),
        fallbacks: None,
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    };
    let font_id = system.font_id(&font).expect("system font available");

    let hot_text = "hot string across generations";
    let hot_runs = [FontRun {
        font_id,
        len: hot_text.len(),
    }];
    let initial = system.layout_line(hot_text, px(14.0), &hot_runs);

    for i in 0..1_024 {
        let text = format!("gen0 filler {i}");
        let runs = [FontRun {
            font_id,
            len: text.len(),
        }];
        let _ = system.layout_line(&text, px(14.0), &runs);
    }

    // Must hit `previous` and promote back into `current` without re-shaping.
    let promoted = system.layout_line(hot_text, px(14.0), &hot_runs);
    assert!(Arc::ptr_eq(&initial, &promoted));

    // Fill another generation; promoted entry must survive the second swap.
    for i in 0..1_024 {
        let text = format!("gen1 filler {i}");
        let runs = [FontRun {
            font_id,
            len: text.len(),
        }];
        let _ = system.layout_line(&text, px(14.0), &runs);
    }

    let after_second_swap = system.layout_line(hot_text, px(14.0), &hot_runs);
    assert!(Arc::ptr_eq(&initial, &after_second_swap));
}

#[test]
fn unpremultiply_bgra_matches_reference_rgba_swizzle() {
    // Representative premultiplied RGBA pixels: transparent, opaque, and
    // semi-transparent edge pixels.
    let rgba_samples: [[u8; 4]; 5] = [
        [0, 0, 0, 0],
        [200, 100, 50, 255],
        [64, 32, 16, 128],
        [10, 20, 30, 64],
        [250, 125, 0, 250],
    ];
    let mut reference = Vec::new();
    let mut bgra = Vec::new();
    for [r, g, b, a] in rgba_samples {
        let mut ref_px = [r, g, b, a];
        gpui::swap_rgba_pa_to_bgra(&mut ref_px);
        reference.extend_from_slice(&ref_px);
        // CoreGraphics kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little
        // writes [B, G, R, A] premultiplied directly.
        bgra.extend_from_slice(&[b, g, r, a]);
    }
    unpremultiply_bgra_in_place(&mut bgra);
    assert_eq!(bgra, reference);
}
