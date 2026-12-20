use criterion::{Criterion, criterion_group, criterion_main};
use gpui_ios::momentum::{MomentumScroller, VelocityTracker};
use std::hint::black_box;
use std::time::{Duration, Instant};

fn bench_momentum(c: &mut Criterion) {
    let mut group = c.benchmark_group("momentum");
    let base = Instant::now();
    let frame_dt = Duration::from_micros(8_333); // 120 Hz touch/display cadence
    let sample_dt = Duration::from_millis(4);

    group.bench_function("velocity_tracker_record", |b| {
        let mut tracker = VelocityTracker::new();
        let mut t = base;
        b.iter(|| {
            t += sample_dt;
            tracker.record_at(black_box(1.0), black_box(2.0), t);
        });
    });
    // Advance simulated timestamps by 4ms per sample (80ms total < 100ms window)
    // and evaluate immediately at the last sample so all 20 samples participate
    // in the exponential weighted regression fit rather than hitting `dt < 1e-6`.
    group.bench_function("velocity_tracker_record_20_then_velocity", |b| {
        b.iter(|| {
            let mut tracker = VelocityTracker::new();
            for index in 0..20_u16 {
                tracker.record_at(
                    f32::from(index) * 8.0,
                    0.0,
                    base + sample_dt * u32::from(index),
                );
            }
            let v = tracker.velocity_at(base + sample_dt * 19 + Duration::from_millis(4));
            debug_assert!(v.0 > 0.0);
            black_box(v)
        });
    });
    group.bench_function("momentum_scroller_fling_step", |b| {
        let mut scroller = MomentumScroller::new();
        b.iter(|| {
            scroller.fling_at(black_box(2_000.0), 0.0, 0.0, 0.0, base);
            let delta = scroller.step_at(base + frame_dt);
            debug_assert!(delta.is_some());
            black_box(delta)
        });
    });
    group.bench_function("momentum_scroller_decay_60_frames", |b| {
        let mut scroller = MomentumScroller::new();
        b.iter(|| {
            scroller.fling_at(black_box(2_500.0), black_box(-1_200.0), 0.0, 0.0, base);
            let mut now = base;
            let mut total_dx = 0.0_f32;
            let mut steps = 0_u32;
            for _ in 0..60_u32 {
                now += frame_dt;
                if let Some(delta) = scroller.step_at(now) {
                    total_dx += delta.dx;
                    steps += 1;
                }
            }
            debug_assert_eq!(steps, 60);
            black_box((total_dx, steps))
        });
    });
    group.finish();
}

criterion_group!(benches, bench_momentum);
criterion_main!(benches);
