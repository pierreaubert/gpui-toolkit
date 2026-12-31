use super::misc::format_spectrum_frequency_label;
use super::misc::logarithmic_frequency_position;
use super::render::render_spectrum_db_axis;
use super::render::render_spectrum_db_axis_zoom_safe;
use super::render::render_spectrum_frequency_axis;
use super::spectrum_axis_theme::SpectrumAxisTheme;
use super::spectrum_db_axis_labels;
use super::spectrum_frequency_axis_labels;
use super::spectrum_zoom_safe_db_axis_labels;
use super::{FREQUENCY_AXIS_LABEL_CACHE, FREQUENCY_AXIS_LABEL_CACHE_CAPACITY};

#[::core::prelude::v1::test]
fn frequency_labels_use_compact_audio_format() {
    assert_eq!(format_spectrum_frequency_label(20.0), "20");
    assert_eq!(format_spectrum_frequency_label(1000.0), "1k");
    assert_eq!(format_spectrum_frequency_label(1500.0), "1.5k");
    assert_eq!(format_spectrum_frequency_label(20_000.0), "20k");
}

#[::core::prelude::v1::test]
fn logarithmic_frequency_position_is_bounded() {
    assert_eq!(logarithmic_frequency_position(20.0, 20.0, 20_000.0), 0.0);
    assert_eq!(
        logarithmic_frequency_position(20_000.0, 20.0, 20_000.0),
        1.0
    );
    let mid = logarithmic_frequency_position(1000.0, 20.0, 20_000.0);
    assert!(mid > 0.0 && mid < 1.0);
    assert_eq!(logarithmic_frequency_position(-1.0, 20.0, 20_000.0), 0.0);
    assert_eq!(
        logarithmic_frequency_position(f32::NAN, 20.0, 20_000.0),
        0.0
    );
}

#[::core::prelude::v1::test]
fn frequency_axis_labels_include_bounds_and_avoid_overlap() {
    let labels = spectrum_frequency_axis_labels(20.0, 20_000.0);
    assert_eq!(labels.first().unwrap().label, "20");
    assert_eq!(labels.first().unwrap().position, 0.0);
    assert_eq!(labels.last().unwrap().label, "20k");
    assert_eq!(labels.last().unwrap().position, 1.0);

    for pair in labels.windows(2) {
        assert!(pair[1].position - pair[0].position > 0.08);
    }
}

#[::core::prelude::v1::test]
fn frequency_axis_labels_are_cached() {
    let labels_a = spectrum_frequency_axis_labels(20.0, 20_000.0);
    let labels_b = spectrum_frequency_axis_labels(20.0, 20_000.0);
    assert!(std::ptr::eq(labels_a.as_ptr(), labels_b.as_ptr()));

    let labels_c = spectrum_frequency_axis_labels(30.0, 20_000.0);
    assert!(!std::ptr::eq(labels_a.as_ptr(), labels_c.as_ptr()));
}

#[::core::prelude::v1::test]
fn frequency_axis_label_cache_is_bounded() {
    for index in 0..=(FREQUENCY_AXIS_LABEL_CACHE_CAPACITY as u32 + 1) {
        let min = 20.0 + index as f32;
        let max = 20_000.0 + index as f32;
        spectrum_frequency_axis_labels(min, max);
    }
    FREQUENCY_AXIS_LABEL_CACHE.with(|cache| {
        assert!(cache.borrow().len() <= FREQUENCY_AXIS_LABEL_CACHE_CAPACITY);
    });
}

#[::core::prelude::v1::test]
fn db_axis_labels_are_stable() {
    let labels = spectrum_db_axis_labels();
    assert_eq!(labels[0].label, "0");
    assert_eq!(labels[3].label, "-60");
    assert!(
        labels
            .windows(2)
            .all(|pair| pair[0].position < pair[1].position)
    );
    // Adjacent labels must stay far enough apart (in axis-relative units)
    // that their text cannot overlap: the old "+3"/"0" pair was only 0.029
    // apart and rendered on top of each other.
    assert!(
        labels
            .windows(2)
            .all(|pair| pair[1].position - pair[0].position > 0.08)
    );
}

#[::core::prelude::v1::test]
fn zoom_safe_db_axis_labels_keep_headroom_ceiling_without_overlap() {
    let labels = spectrum_zoom_safe_db_axis_labels();
    assert_eq!(labels[0].label, "+3");
    assert_eq!(labels[0].position, 0.0);
    assert_eq!(labels[3].label, "-60");
    assert!(!labels.iter().any(|item| item.label == "0"));
    assert!(
        labels
            .windows(2)
            .all(|pair| pair[1].position - pair[0].position > 0.08)
    );

    let zoom_theme = SpectrumAxisTheme::default().zoom_safe();
    assert!(zoom_theme.db_axis_width >= SpectrumAxisTheme::ZOOM_SAFE_DB_AXIS_WIDTH);
    assert!(zoom_theme.show_headroom_ceiling);

    let mut design_theme = SpectrumAxisTheme::default();
    design_theme.apply_design_zoom_safe(&gpui_design::DesignSystem::neutral());
    assert!(design_theme.db_axis_width >= 64.0);
    assert!(design_theme.show_headroom_ceiling);
}

#[::core::prelude::v1::test]
fn axis_render_helpers_are_constructible() {
    let theme = SpectrumAxisTheme::default();
    let _freq_axis = render_spectrum_frequency_axis(20.0, 20_000.0, theme.clone());
    let _db_axis = render_spectrum_db_axis(theme.clone());
    let _db_axis_zoom_safe = render_spectrum_db_axis_zoom_safe(theme);
}
