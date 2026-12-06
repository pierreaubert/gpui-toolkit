//! Momentum scrolling (inertia / fling) for touch-based platforms.

use smallvec::SmallVec;
use std::time::Instant;

const DECELERATION_RATE: f32 = 0.998;
const MIN_VELOCITY: f32 = 30.0;
const MAX_VELOCITY: f32 = 16000.0;
const MAX_SAMPLES: usize = 20;
const VELOCITY_WINDOW_SECS: f64 = 0.10;
/// Maximum finger hold pause before lift-off; longer pauses zero release velocity
/// so hold-then-lift never triggers a phantom fling from older drag samples.
const MAX_IDLE_BEFORE_LIFT_SECS: f64 = 0.045;
const MIN_SAMPLES_FOR_VELOCITY: usize = 2;

#[derive(Clone, Copy, Debug)]
struct Sample {
    x: f32,
    y: f32,
    time: Instant,
}

pub struct VelocityTracker {
    samples: [Option<Sample>; MAX_SAMPLES],
    index: usize,
}

impl Default for VelocityTracker {
    fn default() -> Self {
        Self {
            samples: [None; MAX_SAMPLES],
            index: 0,
        }
    }
}

impl VelocityTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, x: f32, y: f32) {
        self.record_at(x, y, Instant::now());
    }

    pub fn record_at(&mut self, x: f32, y: f32, time: Instant) {
        self.samples[self.index] = Some(Sample { x, y, time });
        self.index = (self.index + 1) % MAX_SAMPLES;
    }

    pub fn velocity(&self) -> (f32, f32) {
        self.velocity_at(Instant::now())
    }

    pub fn velocity_at(&self, now: Instant) -> (f32, f32) {
        let mut recent: SmallVec<[&Sample; MAX_SAMPLES]> = SmallVec::new();
        for s in self.samples.iter().flatten() {
            let age = now.saturating_duration_since(s.time).as_secs_f64();
            if age <= VELOCITY_WINDOW_SECS {
                recent.push(s);
            }
        }
        if recent.len() < MIN_SAMPLES_FOR_VELOCITY {
            return (0.0, 0.0);
        }
        recent.sort_by_key(|a| a.time);
        let newest = recent[recent.len() - 1];
        if now.saturating_duration_since(newest.time).as_secs_f64() > MAX_IDLE_BEFORE_LIFT_SECS {
            return (0.0, 0.0);
        }
        if recent.len() >= 3 {
            let (wvx, wvy) = weighted_velocity(&recent);
            return (clamp_velocity(wvx), clamp_velocity(wvy));
        }
        let first = recent[0];
        let last = newest;
        let dt = last.time.saturating_duration_since(first.time).as_secs_f64();
        if dt < 1e-6 {
            return (0.0, 0.0);
        }
        let vx = (f64::from(last.x - first.x) / dt) as f32;
        let vy = (f64::from(last.y - first.y) / dt) as f32;
        (clamp_velocity(vx), clamp_velocity(vy))
    }

    pub fn reset(&mut self) {
        self.samples = [None; MAX_SAMPLES];
        self.index = 0;
    }
}

fn weighted_velocity(samples: &[&Sample]) -> (f32, f32) {
    if samples.len() < 2 {
        return (0.0, 0.0);
    }
    let t0 = samples[0].time;
    let n = samples.len();
    let total_span = samples[n - 1]
        .time
        .saturating_duration_since(t0)
        .as_secs_f64();
    if total_span < 1e-6 {
        return (0.0, 0.0);
    }
    let mut sum_w = 0.0_f64;
    let mut sum_wt = 0.0_f64;
    let mut sum_wt2 = 0.0_f64;
    let mut sum_wx = 0.0_f64;
    let mut sum_wy = 0.0_f64;
    let mut sum_wtx = 0.0_f64;
    let mut sum_wty = 0.0_f64;
    for s in samples {
        let t = s.time.saturating_duration_since(t0).as_secs_f64();
        let w = (2.0 * t / total_span).exp();
        sum_w += w;
        sum_wt += w * t;
        sum_wt2 += w * t * t;
        sum_wx += w * f64::from(s.x);
        sum_wy += w * f64::from(s.y);
        sum_wtx += w * t * f64::from(s.x);
        sum_wty += w * t * f64::from(s.y);
    }
    let denom = sum_w * sum_wt2 - sum_wt * sum_wt;
    if denom.abs() < 1e-12 {
        let first = samples[0];
        let last = samples[n - 1];
        return (
            (f64::from(last.x - first.x) / total_span) as f32,
            (f64::from(last.y - first.y) / total_span) as f32,
        );
    }
    let vx = (sum_w * sum_wtx - sum_wt * sum_wx) / denom;
    let vy = (sum_w * sum_wty - sum_wt * sum_wy) / denom;
    (vx as f32, vy as f32)
}

fn clamp_velocity(v: f32) -> f32 {
    v.clamp(-MAX_VELOCITY, MAX_VELOCITY)
}

pub struct MomentumScroller {
    vx: f32,
    vy: f32,
    last_x: f32,
    last_y: f32,
    active: bool,
    last_time: Instant,
}

impl Default for MomentumScroller {
    fn default() -> Self {
        Self {
            vx: 0.0,
            vy: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            active: false,
            last_time: Instant::now(),
        }
    }
}

impl MomentumScroller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fling(&mut self, vx: f32, vy: f32, last_x: f32, last_y: f32) {
        self.fling_at(vx, vy, last_x, last_y, Instant::now());
    }

    pub fn fling_at(&mut self, vx: f32, vy: f32, last_x: f32, last_y: f32, now: Instant) {
        let speed = (vx * vx + vy * vy).sqrt();
        if speed < MIN_VELOCITY {
            self.active = false;
            return;
        }
        self.vx = vx;
        self.vy = vy;
        self.last_x = last_x;
        self.last_y = last_y;
        self.active = true;
        self.last_time = now;
    }

    pub fn step(&mut self) -> Option<MomentumDelta> {
        self.step_at(Instant::now())
    }

    pub fn step_at(&mut self, now: Instant) -> Option<MomentumDelta> {
        if !self.active {
            return None;
        }
        let dt = now.saturating_duration_since(self.last_time).as_secs_f64() as f32;
        if dt < 1e-6 {
            return None;
        }
        self.last_time = now;
        let dt = dt.min(0.033);
        let dt_ms = dt * 1000.0;
        let decay = DECELERATION_RATE.powf(dt_ms);
        let ln_r = DECELERATION_RATE.ln();
        let displacement_factor = if ln_r.abs() > 1e-9 {
            (decay - 1.0) / (ln_r * 1000.0)
        } else {
            dt
        };
        let dx = self.vx * displacement_factor;
        let dy = self.vy * displacement_factor;
        // Keep `last_x` / `last_y` anchored at the finger lift-off point so
        // synthetic ScrollWheelEvents continue hit-testing the original scroll
        // container instead of walking off-screen during a fling.
        self.vx *= decay;
        self.vy *= decay;
        let speed = (self.vx * self.vx + self.vy * self.vy).sqrt();
        if speed < MIN_VELOCITY {
            self.active = false;
            if dx.abs() < 0.1 && dy.abs() < 0.1 {
                return None;
            }
        }
        Some(MomentumDelta {
            dx,
            dy,
            position_x: self.last_x,
            position_y: self.last_y,
        })
    }

    pub fn cancel(&mut self) {
        self.active = false;
        self.vx = 0.0;
        self.vy = 0.0;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Returns true if the scroller has naturally decelerated to a stop.
    /// This is only meaningful when called after `step()` returned `None`
    /// while the scroller was previously active.
    pub fn is_finished(&self) -> bool {
        !self.active
    }

    pub fn position_x(&self) -> f32 {
        self.last_x
    }

    pub fn position_y(&self) -> f32 {
        self.last_y
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MomentumDelta {
    pub dx: f32,
    pub dy: f32,
    pub position_x: f32,
    pub position_y: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn test_momentum_scroller_is_finished() {
        let mut scroller = MomentumScroller::new();
        assert!(scroller.is_finished());

        scroller.fling(100.0, 0.0, 0.0, 0.0);
        assert!(!scroller.is_finished());

        // Exhaust the fling
        while scroller.is_active() {
            scroller.last_time = Instant::now()
                .checked_sub(Duration::from_millis(33))
                .unwrap();
            let _ = scroller.step();
        }
        assert!(scroller.is_finished());
    }

    #[test]
    fn test_step_may_return_none_without_finishing() {
        let mut scroller = MomentumScroller::new();
        scroller.fling(100.0, 0.0, 0.0, 0.0);

        // First step should produce a delta
        scroller.last_time = Instant::now()
            .checked_sub(Duration::from_millis(16))
            .unwrap();
        assert!(scroller.step().is_some());

        // A sub-microsecond step returns None
        // without the scroller being finished.
        scroller.last_time = Instant::now();
        let result = scroller.step();
        assert!(result.is_none());
        assert!(
            scroller.is_active(),
            "scroller should still be active after sub-microsecond dt"
        );
        assert!(
            !scroller.is_finished(),
            "scroller should not be finished after sub-microsecond dt"
        );
    }

    #[test]
    fn momentum_position_stays_anchored_at_liftoff_while_deltas_decay() {
        let mut scroller = MomentumScroller::new();
        let t0 = Instant::now();
        scroller.fling_at(1_000.0, 500.0, 10.0, 20.0, t0);

        let first = scroller
            .step_at(t0 + Duration::from_millis(16))
            .expect("first momentum step");
        assert_eq!(first.position_x, 10.0);
        assert_eq!(first.position_y, 20.0);
        assert!(first.dx > 0.0);
        assert!(first.dy > 0.0);

        let second = scroller
            .step_at(t0 + Duration::from_millis(32))
            .expect("second momentum step");
        assert_eq!(second.position_x, 10.0);
        assert_eq!(second.position_y, 20.0);
        assert!(second.dx > 0.0 && second.dx < first.dx);
        assert!(second.dy > 0.0 && second.dy < first.dy);
    }

    #[test]
    fn hold_then_lift_suppresses_phantom_fling() {
        let mut tracker = VelocityTracker::new();
        let t0 = Instant::now();
        tracker.record_at(0.0, 0.0, t0);
        tracker.record_at(0.0, -80.0, t0 + Duration::from_millis(8));
        tracker.record_at(0.0, -160.0, t0 + Duration::from_millis(16));

        // Immediate lift produces strong fling velocity.
        let (_, vy_fast) = tracker.velocity_at(t0 + Duration::from_millis(20));
        assert!(vy_fast < -1_000.0);

        // Holding finger stationary for >45ms before lift produces zero velocity.
        let (vx_hold, vy_hold) = tracker.velocity_at(t0 + Duration::from_millis(70));
        assert_eq!((vx_hold, vy_hold), (0.0, 0.0));
    }

    #[test]
    fn repeated_submicrosecond_steps_accumulate_elapsed_time() {
        let mut scroller = MomentumScroller::new();
        let t0 = Instant::now();
        scroller.fling_at(500.0, 0.0, 25.0, 50.0, t0);

        assert!(scroller.step_at(t0 + Duration::from_nanos(400)).is_none());
        assert!(scroller.step_at(t0 + Duration::from_nanos(800)).is_none());
        let step = scroller
            .step_at(t0 + Duration::from_nanos(1_200))
            .expect("accumulated elapsed time crosses 1us threshold");
        assert!(step.dx > 0.0);
        assert_eq!(step.position_x, 25.0);
        assert_eq!(step.position_y, 50.0);
    }

    #[test]
    fn velocity_tracker_computes_release_velocity() {
        let mut tracker = VelocityTracker::new();
        tracker.record(0.0, 0.0);
        thread::sleep(Duration::from_millis(8));
        tracker.record(50.0, 0.0);
        thread::sleep(Duration::from_millis(8));
        tracker.record(100.0, 0.0);

        let (vx, vy) = tracker.velocity();
        assert!(vx > 0.0, "velocity should be positive after rightward drag");
        assert_eq!(vy, 0.0);
        assert!(vx.abs() <= MAX_VELOCITY);
    }
}
