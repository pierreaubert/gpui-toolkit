//! Hot-path benchmarks for `gpui-audio-kit` metering and formatting primitives.
//!
//! Covers:
//! - [`MeterFifo::push_frame`] + [`MeterFifo::snapshot_shared`] (both fresh-frame
//!   and idle cached-`Arc` reuse paths) and [`MeterFifo::snapshot`],
//! - [`MeterData::update`] (linear and dBFS ballistics) and [`MeterData::update_with_dt`],
//! - [`format_meter_value`] (cache hits, live-meter sub-0.1 dB jitter, cold sweeps,
//!   and non-finite fallback).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use gpui_audio_kit::meter::format_meter_value;
use gpui_audio_kit::{MeterData, MeterFifo};
use std::hint::black_box;

fn sample_frame(channels: usize, base_db: f32) -> Vec<f32> {
    (0..channels)
        .map(|i| base_db - (i % 16) as f32 * 1.25)
        .collect()
}

fn bench_meter_fifo(c: &mut Criterion) {
    let mut group = c.benchmark_group("meter_fifo");

    for &channels in &[2usize, 16, 256] {
        let frame_a = sample_frame(channels, -6.0);
        let frame_b = sample_frame(channels, -18.5);

        group.bench_with_input(
            BenchmarkId::new("push_frame", channels),
            &channels,
            |b, &ch| {
                let fifo = MeterFifo::new(ch);
                let mut toggle = false;
                b.iter(|| {
                    toggle = !toggle;
                    let frame = if toggle { &frame_a } else { &frame_b };
                    fifo.push_frame(black_box(frame));
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("push_then_snapshot_shared", channels),
            &channels,
            |b, &ch| {
                let fifo = MeterFifo::new(ch);
                let mut scratch = Vec::with_capacity(ch);
                let mut toggle = false;
                b.iter(|| {
                    toggle = !toggle;
                    let frame = if toggle { &frame_a } else { &frame_b };
                    fifo.push_frame(black_box(frame));
                    let shared = fifo.snapshot_shared(&mut scratch);
                    debug_assert_eq!(shared.len(), ch);
                    black_box(shared)
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("snapshot_shared_idle", channels),
            &channels,
            |b, &ch| {
                let fifo = MeterFifo::new(ch);
                fifo.push_frame(&frame_a);
                let mut scratch = Vec::with_capacity(ch);
                let _ = fifo.snapshot_shared(&mut scratch);
                b.iter(|| {
                    let shared = fifo.snapshot_shared(&mut scratch);
                    black_box(shared)
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("push_then_snapshot_reuse", channels),
            &channels,
            |b, &ch| {
                let fifo = MeterFifo::new(ch);
                let mut scratch = Vec::with_capacity(ch);
                let mut toggle = false;
                b.iter(|| {
                    toggle = !toggle;
                    let frame = if toggle { &frame_a } else { &frame_b };
                    fifo.push_frame(black_box(frame));
                    let fresh = fifo.snapshot(&mut scratch);
                    debug_assert!(fresh);
                    black_box((fresh, scratch[0]))
                });
            },
        );
    }

    group.finish();
}

fn bench_meter_data(c: &mut Criterion) {
    let mut group = c.benchmark_group("meter_data");

    for &channels in &[2usize, 16, 64] {
        let lin_loud: Vec<f32> = (0..channels)
            .map(|i| 0.55 + (i % 8) as f32 * 0.05)
            .collect();
        let lin_quiet: Vec<f32> = (0..channels)
            .map(|i| 0.12 + (i % 8) as f32 * 0.02)
            .collect();

        group.bench_with_input(
            BenchmarkId::new("update_linear", channels),
            &channels,
            |b, &ch| {
                let mut data = MeterData::new(ch);
                let mut step = 0_u32;
                b.iter(|| {
                    step = step.wrapping_add(1);
                    let frame = if step.is_multiple_of(4) {
                        &lin_loud
                    } else {
                        &lin_quiet
                    };
                    data.update(black_box(frame), black_box(0.8));
                    black_box((data.levels[0], data.peaks[0]))
                });
            },
        );

        let db_loud = sample_frame(channels, -6.0);
        let db_quiet = sample_frame(channels, -48.0);

        group.bench_with_input(
            BenchmarkId::new("update_dbfs", channels),
            &channels,
            |b, &ch| {
                let mut data = MeterData::new_db(ch, -100.0);
                let mut step = 0_u32;
                b.iter(|| {
                    step = step.wrapping_add(1);
                    let frame = if step.is_multiple_of(4) {
                        &db_loud
                    } else {
                        &db_quiet
                    };
                    data.update(black_box(frame), black_box(0.8));
                    black_box((data.levels[0], data.peaks[0]))
                });
            },
        );
    }

    let db_loud_16 = sample_frame(16, -6.0);
    let db_quiet_16 = sample_frame(16, -48.0);
    group.bench_function("update_with_dt_dbfs_16", |b| {
        let mut data = MeterData::new_db(16, -100.0);
        let mut step = 0_u32;
        b.iter(|| {
            step = step.wrapping_add(1);
            let frame = if step.is_multiple_of(4) {
                &db_loud_16
            } else {
                &db_quiet_16
            };
            data.update_with_dt(
                black_box(frame),
                black_box(1.0 / 60.0),
                black_box(0.005),
                black_box(0.300),
                black_box(20.0),
            );
            black_box((data.levels[0], data.peaks[0]))
        });
    });

    group.finish();
}

fn bench_format_meter_value(c: &mut Criterion) {
    let mut group = c.benchmark_group("format_meter_value");

    // 16 steady readings that fit comfortably inside the 256-entry thread-local cache.
    let steady_values: [f64; 16] = [
        -60.0, -48.0, -36.5, -24.2, -18.0, -14.3, -12.0, -9.5, -6.0, -3.2, -1.5, -0.5, -0.1, 0.0,
        0.5, 1.2,
    ];
    for &v in &steady_values {
        let _ = format_meter_value(v);
    }
    group.bench_function("cache_hit_steady", |b| {
        let mut idx = 0usize;
        b.iter(|| {
            let v = steady_values[idx & 15];
            idx = idx.wrapping_add(1);
            black_box(format_meter_value(black_box(v)))
        });
    });

    // Live-meter fractional jitter: every sample has distinct f64 bits while
    // rounding to the same "{:.1}" string ("-12.3"), verifying zero cache thrash.
    let _ = format_meter_value(-12.3);
    group.bench_function("cache_hit_jitter", |b| {
        let mut tick = 0_u32;
        b.iter(|| {
            tick = (tick + 1) & 63;
            let offset = (f64::from(tick) - 32.0) * 0.001;
            black_box(format_meter_value(black_box(-12.3 + offset)))
        });
    });

    // Sweep 512 distinct tenths of a dB (> 256-entry cache) to exercise eviction + allocation.
    group.bench_function("cache_sweep_512_distinct", |b| {
        let mut step = 0_u32;
        b.iter(|| {
            step = (step + 1) & 511;
            let db = -60.0 + f64::from(step) * 0.1;
            black_box(format_meter_value(black_box(db)))
        });
    });

    let non_finite = [f64::NAN, f64::NEG_INFINITY, f64::INFINITY];
    group.bench_function("non_finite", |b| {
        let mut idx = 0usize;
        b.iter(|| {
            let v = non_finite[idx % non_finite.len()];
            idx = idx.wrapping_add(1);
            black_box(format_meter_value(black_box(v)))
        });
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_meter_fifo,
    bench_meter_data,
    bench_format_meter_value,
);
criterion_main!(benches);
