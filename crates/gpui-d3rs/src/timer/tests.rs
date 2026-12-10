use super::Timer;
use super::interval::interval;
use super::misc::now;
use super::misc::timer_flush;
use super::timeout::timeout;
use super::timer;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, atomic::AtomicUsize};
use std::thread;
use std::time::Duration;
use web_time::Instant;

/// Poll `cond` until it holds or the deadline passes. Timer tests must
/// wait for the *condition* the contract promises, never for a fixed
/// sleep that a loaded runner can overshoot or undershoot.
fn wait_until(timeout: Duration, cond: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    cond()
}

const DEADLINE: Duration = Duration::from_secs(10);

#[test]
fn test_now_monotonic() {
    let t1 = now();
    assert!(
        wait_until(DEADLINE, || now() > t1),
        "now() must advance past {t1}"
    );
}

#[test]
fn test_now_epoch_consistent() {
    let t1 = now();
    let t2 = now();
    let t3 = now();
    assert!(t1 <= t2);
    assert!(t2 <= t3);
}

#[test]
fn test_timer_basic() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let timer = Timer::new(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
            counter_clone.load(Ordering::SeqCst) < 3
        },
        None,
        None,
    );

    assert!(timer.try_join(DEADLINE), "timer thread must finish");

    assert_eq!(counter.load(Ordering::SeqCst), 3);
}

#[test]
fn test_timer_stop() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let timer = timer(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
            true // Never stop by itself
        },
        None,
        None,
    );

    assert!(
        wait_until(DEADLINE, || counter.load(Ordering::SeqCst) > 0),
        "Timer should have ticked at least once"
    );
    timer.stop();
    assert!(timer.try_join(DEADLINE), "stopped timer thread must finish");

    // After stop + join the count is final: no further ticks may arrive.
    let final_count = counter.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(
        counter.load(Ordering::SeqCst),
        final_count,
        "stopped timer must not tick again"
    );
}

#[test]
fn test_timer_with_delay() {
    let start = now();
    let fired_at = Arc::new(Mutex::new(0.0));
    let fired_at_clone = fired_at.clone();

    let t = timer(
        move |elapsed| {
            *fired_at_clone.lock().unwrap() = elapsed;
            false // Fire once
        },
        Some(50.0), // 50ms delay
        None,
    );

    assert!(t.try_join(DEADLINE), "delayed timer thread must finish");

    let fired = *fired_at.lock().unwrap();
    let elapsed = now() - start;

    // The one wall-clock assertion that is a real contract: the callback
    // must not fire before its delay (20% slack for clock granularity).
    assert!(
        elapsed >= 40.0,
        "Timer fired early: {elapsed}ms for a 50ms delay"
    );
    assert!(fired >= 0.0, "Fired elapsed should be >= 0");
}

#[test]
fn test_timeout_fires_once() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let t = timeout(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        },
        10.0,
        None,
    );

    assert!(t.try_join(DEADLINE), "timeout thread must finish");

    // Should have fired exactly once
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

#[test]
fn test_timeout_stop_before_fire() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let t = timeout(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
        },
        1000.0, // Long delay
        None,
    );

    // Stop well before the 1000ms deadline; after join the count is final.
    thread::sleep(Duration::from_millis(10));
    t.stop();
    assert!(t.try_join(DEADLINE), "stopped timeout thread must finish");

    assert_eq!(counter.load(Ordering::SeqCst), 0);
}

#[test]
fn test_interval_fires_repeatedly() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let t = interval(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
            counter_clone.load(Ordering::SeqCst) < 3
        },
        20.0, // 20ms interval
        None,
    );

    assert!(t.try_join(DEADLINE), "interval thread must finish");

    assert_eq!(counter.load(Ordering::SeqCst), 3);
}

#[test]
fn test_interval_timing() {
    let times = Arc::new(Mutex::new(Vec::new()));
    let times_clone = times.clone();

    let t = interval(
        move |elapsed| {
            times_clone.lock().unwrap().push(elapsed);
            times_clone.lock().unwrap().len() < 4
        },
        30.0, // 30ms interval
        None,
    );

    assert!(t.try_join(DEADLINE), "interval thread must finish");

    let recorded = times.lock().unwrap();
    assert_eq!(recorded.len(), 4);

    // Contract: fires are strictly ordered and spread over the interval
    // count, not coalesced into one burst. Four fires at a 30ms interval
    // span ~90ms; require half of that so clock granularity cannot flake
    // it, while a burst-fire bug (span ~0) still fails.
    for i in 1..recorded.len() {
        assert!(
            recorded[i] > recorded[i - 1],
            "interval fires must be strictly increasing: {recorded:?}"
        );
    }
    let span = recorded[3] - recorded[0];
    assert!(span >= 45.0, "interval fires coalesced: span {span}ms");
}

#[test]
fn test_timer_restart() {
    let counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = counter.clone();

    let mut t = timer(
        move |_elapsed| {
            counter_clone.fetch_add(1, Ordering::SeqCst);
            counter_clone.load(Ordering::SeqCst) < 2
        },
        None,
        None,
    );

    assert!(
        wait_until(DEADLINE, || counter.load(Ordering::SeqCst) >= 2),
        "First timer should have completed"
    );

    // Restart with new callback
    let counter2 = Arc::new(AtomicUsize::new(0));
    let counter2_clone = counter2.clone();

    t.restart(
        move |_elapsed| {
            counter2_clone.fetch_add(1, Ordering::SeqCst);
            counter2_clone.load(Ordering::SeqCst) < 2
        },
        None,
        None,
    );

    assert!(t.try_join(DEADLINE), "restarted timer thread must finish");

    assert!(
        counter2.load(Ordering::SeqCst) >= 2,
        "Restarted timer should have run"
    );
}

#[test]
fn test_timer_flush() {
    // Just ensure it doesn't panic and initializes the epoch
    timer_flush();
    let t = now();
    assert!(t >= 0.0);
}

#[test]
fn test_multiple_timers() {
    let counter1 = Arc::new(AtomicUsize::new(0));
    let counter1_clone = counter1.clone();

    let counter2 = Arc::new(AtomicUsize::new(0));
    let counter2_clone = counter2.clone();

    let t1 = timer(
        move |_| {
            counter1_clone.fetch_add(1, Ordering::SeqCst);
            counter1_clone.load(Ordering::SeqCst) < 3
        },
        None,
        None,
    );

    let t2 = timer(
        move |_| {
            counter2_clone.fetch_add(1, Ordering::SeqCst);
            counter2_clone.load(Ordering::SeqCst) < 5
        },
        None,
        None,
    );

    assert!(t1.try_join(DEADLINE), "first timer thread must finish");
    assert!(t2.try_join(DEADLINE), "second timer thread must finish");

    assert_eq!(counter1.load(Ordering::SeqCst), 3);
    assert_eq!(counter2.load(Ordering::SeqCst), 5);
}

#[test]
fn test_timer_is_stopped() {
    let t = timer(|_| true, None, None);
    assert!(!t.is_stopped());
    t.stop();
    assert!(t.is_stopped());
}

#[test]
fn try_join_times_out_without_blocking() {
    let timer = timeout(|_| {}, 1_000.0, None);

    assert!(!timer.try_join(Duration::from_millis(1)));
    timer.stop();
    assert!(timer.try_join(Duration::from_millis(100)));
}

#[test]
fn test_timer_id_unique() {
    let t1 = timer(|_| false, None, None);
    let t2 = timer(|_| false, None, None);
    let t3 = timer(|_| false, None, None);

    assert_ne!(t1.id(), t2.id());
    assert_ne!(t2.id(), t3.id());
    assert_ne!(t1.id(), t3.id());
}
