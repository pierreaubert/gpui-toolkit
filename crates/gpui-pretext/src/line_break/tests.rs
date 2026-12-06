use std::borrow::Cow;

use super::fitness_class::FitnessClass;
use super::knuth_plass_params::KnuthPlassParams;
use super::misc::badness;
use super::types::{
    KPItem, KpItemCacheStore, LineBreakStrategy, PreparedLineBreakData, PreparedLineChunk,
    knuth_plass_chunk, knuth_plass_chunk_breaks_scratch_capacity,
    knuth_plass_total_scratch_bytes,
};
use crate::analysis::SegmentBreakKind;
use crate::layout::KpItemCacheKey;

mod misc;

#[test]
fn test_kp_fitness_class_from_ratio() {
    assert_eq!(FitnessClass::from_ratio(-1.0), FitnessClass::Tight);
    assert_eq!(FitnessClass::from_ratio(-0.3), FitnessClass::Normal);
    assert_eq!(FitnessClass::from_ratio(0.0), FitnessClass::Normal);
    assert_eq!(FitnessClass::from_ratio(0.7), FitnessClass::Loose);
    assert_eq!(FitnessClass::from_ratio(1.5), FitnessClass::VeryLoose);
}

#[test]
fn test_kp_badness() {
    assert!((badness(0.0) - 0.0).abs() < 1e-6);
    assert!((badness(1.0) - 100.0).abs() < 1e-6);
    assert!((badness(-1.0) - 100.0).abs() < 1e-6);
    assert_eq!(badness(f64::INFINITY), 10000.0);
    // badness(0.5) = 100 * 0.125 = 12.5
    assert!((badness(0.5) - 12.5).abs() < 1e-6);
}

#[test]
fn test_kp_line_break_strategy_default() {
    assert_eq!(LineBreakStrategy::default(), LineBreakStrategy::Greedy);
}

#[test]
fn test_kp_params_default() {
    let params = KnuthPlassParams::default();
    assert_eq!(params.line_penalty, 0.0);
    assert_eq!(params.hyphen_penalty, 50.0);
    assert_eq!(params.flagged_demerits, 3000.0);
    assert_eq!(params.fitness_demerits, 10000.0);
    assert_eq!(params.tolerance, 2.0);
    assert!(params.looseness_recovery);
}

#[test]
fn knuth_plass_chunk_reuses_buffers() {
    let items: Vec<KPItem> = vec![
        KPItem {
            segment_index: 0,
            grapheme_index: 0,
            total_width: 0.0,
            total_stretch: 0.0,
            total_shrink: 0.0,
            penalty: f64::NEG_INFINITY,
            flagged: false,
            break_width: 0.0,
            glue_width: 0.0,
            glue_stretch: 0.0,
            glue_shrink: 0.0,
        },
        KPItem {
            segment_index: 1,
            grapheme_index: 0,
            total_width: 50.0,
            total_stretch: 25.0,
            total_shrink: 16.5,
            penalty: 0.0,
            flagged: false,
            break_width: 0.0,
            glue_width: 0.0,
            glue_stretch: 0.0,
            glue_shrink: 0.0,
        },
        KPItem {
            segment_index: 2,
            grapheme_index: 0,
            total_width: 100.0,
            total_stretch: 0.0,
            total_shrink: 0.0,
            penalty: f64::NEG_INFINITY,
            flagged: false,
            break_width: 0.0,
            glue_width: 0.0,
            glue_stretch: 0.0,
            glue_shrink: 0.0,
        },
    ];

    let params = KnuthPlassParams::default();
    let _ = knuth_plass_chunk(&items, 80.0, &params, params.tolerance);
    let cap_after_first = knuth_plass_chunk_breaks_scratch_capacity();

    let _ = knuth_plass_chunk(&items, 80.0, &params, params.tolerance);
    let cap_after_second = knuth_plass_chunk_breaks_scratch_capacity();

    assert_eq!(
        cap_after_first, cap_after_second,
        "knuth_plass_chunk breaks scratch buffer should be reused"
    );
}

#[test]
fn prepared_line_break_data_slice_avoids_owned_allocation() {
    let data = PreparedLineBreakData {
        widths: Cow::Borrowed(&[50.0, 50.0]),
        line_end_fit_advances: Cow::Borrowed(&[0.0, 0.0]),
        line_end_paint_advances: Cow::Borrowed(&[50.0, 50.0]),
        kinds: Cow::Borrowed(&[SegmentBreakKind::Text, SegmentBreakKind::Text]),
        simple_line_walk_fast_path: false,
        breakable_widths: Cow::Borrowed(&[None, None]),
        breakable_prefix_widths: Cow::Borrowed(&[None, None]),
        discretionary_hyphen_width: 0.0,
        tab_stop_advance: 0.0,
        chunks: Cow::Borrowed(&[PreparedLineChunk {
            start_segment_index: 0,
            end_segment_index: 2,
            consumed_end_segment_index: 2,
        }]),
        start_segment: 0,
        end_segment: 2,
        kp_item_cache: None,
    };

    // Slicing exactly the existing chunk should keep the chunk list borrowed.
    let sliced = data.slice(0, 2, 2);
    assert!(
        matches!(sliced.chunks, Cow::Borrowed(_)),
        "slice aligned with existing chunk should return Cow::Borrowed"
    );
}

#[test]
fn kp_item_cache_enforces_entry_and_byte_caps_fifo() {
    let mut cache = KpItemCacheStore::new();
    assert!(cache.is_empty());

    let dummy_item = KPItem {
        segment_index: 0,
        grapheme_index: 0,
        total_width: 10.0,
        total_stretch: 2.0,
        total_shrink: 1.0,
        penalty: 0.0,
        flagged: false,
        break_width: 0.0,
        glue_width: 0.0,
        glue_stretch: 0.0,
        glue_shrink: 0.0,
    };

    // Insert 300 small entries -> capped at 256, oldest 44 evicted FIFO.
    let small: std::sync::Arc<[KPItem]> = vec![dummy_item.clone(); 2].into();
    for i in 0..300usize {
        let key = KpItemCacheKey {
            start_segment: i,
            end_segment: i + 1,
            line_penalty: 0,
            hyphen_penalty: 0,
            prefer_prefix_widths: false,
        };
        cache.insert(key, small.clone());
    }
    assert_eq!(cache.len(), 256);
    assert!(
        cache
            .get(&KpItemCacheKey {
                start_segment: 0,
                end_segment: 1,
                line_penalty: 0,
                hyphen_penalty: 0,
                prefer_prefix_widths: false,
            })
            .is_none()
    );
    assert!(
        cache
            .get(&KpItemCacheKey {
                start_segment: 44,
                end_segment: 45,
                line_penalty: 0,
                hyphen_penalty: 0,
                prefer_prefix_widths: false,
            })
            .is_some()
    );

    // Insert large entries -> byte cap (1 MiB) enforced even well below 256 entries.
    let mut byte_cache = KpItemCacheStore::new();
    let large: std::sync::Arc<[KPItem]> = vec![dummy_item; 4096].into();
    for i in 0..20usize {
        let key = KpItemCacheKey {
            start_segment: i,
            end_segment: i + 4096,
            line_penalty: 0,
            hyphen_penalty: 0,
            prefer_prefix_widths: false,
        };
        byte_cache.insert(key, large.clone());
    }
    assert!(byte_cache.retained_bytes() <= 1024 * 1024);
    assert!(byte_cache.len() < 20);
}

#[test]
fn knuth_plass_chunk_shrinks_oversized_tls_scratch() {
    // Build a huge paragraph (> 64 KiB of nodes/breaks) to force TLS growth.
    let n = 6000usize;
    let mut items = Vec::with_capacity(n + 2);
    items.push(KPItem {
        segment_index: 0,
        grapheme_index: 0,
        total_width: 0.0,
        total_stretch: 0.0,
        total_shrink: 0.0,
        penalty: f64::NEG_INFINITY,
        flagged: false,
        break_width: 0.0,
        glue_width: 0.0,
        glue_stretch: 0.0,
        glue_shrink: 0.0,
    });
    for i in 1..=n {
        items.push(KPItem {
            segment_index: i,
            grapheme_index: 0,
            total_width: (i as f64) * 40.0,
            total_stretch: (i as f64) * 15.0,
            total_shrink: (i as f64) * 8.0,
            penalty: if i == n { f64::NEG_INFINITY } else { 0.0 },
            flagged: false,
            break_width: 0.0,
            glue_width: 0.0,
            glue_stretch: 0.0,
            glue_shrink: 0.0,
        });
    }

    let params = KnuthPlassParams::default();
    let res = knuth_plass_chunk(&items, 120.0, &params, params.tolerance);
    assert!(res.is_some());

    // 4 scratch buffers * 64 KiB cap = 256 KiB ceiling (with allocator rounding slack).
    let retained = knuth_plass_total_scratch_bytes();
    assert!(
        retained <= 4 * 64 * 1024 + 4096,
        "expected bounded TLS scratch bytes after large outlier, got {retained}"
    );
}
