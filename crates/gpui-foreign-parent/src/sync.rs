//! Multi-threaded variants of the host/guest policies.
//!
//! The `Cell`-based policies assume main-thread-only use. Hosts that drive
//! editors from several threads (Android JNI: UI thread, `Choreographer`,
//! binder threads) use these `Mutex`-based equivalents, which keep identical
//! semantics: coalescing, debounce convergence, and take–invoke–restore
//! callback storage.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
use web_time::Instant;

use super::{DEFAULT_FRAME_MIN_INTERVAL, DEFAULT_RESIZE_DEBOUNCE_INTERVAL};

/// Recover policy state from a poisoned lock.
///
/// Guarded policy state is plain data (timestamps, sizes, flags), so a
/// panic on another thread never invalidates it; failing open keeps
/// frames flowing instead of wedging the host pump.
fn unpoison<T>(
    guard: std::sync::LockResult<std::sync::MutexGuard<'_, T>>,
) -> std::sync::MutexGuard<'_, T> {
    guard.unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Sentinel `last_forward_ns` value indicating no frame has been forwarded yet.
/// Actual timestamps are stored as `elapsed_nanos + 1` relative to `origin`.
const NEVER_FORWARDED: u64 = 0;

/// Coalesces host-pump overdrive; safe to share across threads.
#[derive(Debug)]
pub struct SyncFrameThrottle {
    origin: Instant,
    min_interval_ns: u64,
    last_forward_ns: AtomicU64,
    coalesced: AtomicUsize,
}

impl SyncFrameThrottle {
    /// Create a throttle with an explicit minimum interval.
    #[must_use]
    pub fn new(min_interval: Duration) -> Self {
        Self {
            origin: Instant::now(),
            min_interval_ns: u64::try_from(min_interval.as_nanos()).unwrap_or(u64::MAX),
            last_forward_ns: AtomicU64::new(NEVER_FORWARDED),
            coalesced: AtomicUsize::new(0),
        }
    }

    /// True when this tick should be forwarded to the guest frame
    /// callback. A tick inside the minimum interval is counted as
    /// coalesced and reports false.
    pub fn should_forward(&self) -> bool {
        if self.min_interval_ns == 0 {
            return true;
        }
        self.claim_at(Instant::now())
    }

    fn claim_at(&self, now: Instant) -> bool {
        if self.min_interval_ns == 0 {
            return true;
        }
        let elapsed_ns = u64::try_from(now.saturating_duration_since(self.origin).as_nanos())
            .unwrap_or(u64::MAX - 1)
            .min(u64::MAX - 1);
        let encoded_now = elapsed_ns + 1;

        let mut last = self.last_forward_ns.load(Ordering::Acquire);
        loop {
            if last != NEVER_FORWARDED && encoded_now.saturating_sub(last) < self.min_interval_ns {
                self.coalesced.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            match self.last_forward_ns.compare_exchange_weak(
                last,
                encoded_now,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(current) => last = current,
            }
        }
    }

    /// Ticks coalesced so far. Realtime health signal for the host.
    #[must_use]
    pub fn coalesced(&self) -> usize {
        self.coalesced.load(Ordering::Relaxed)
    }
}

impl Default for SyncFrameThrottle {
    fn default() -> Self {
        Self::new(DEFAULT_FRAME_MIN_INTERVAL)
    }
}

/// Debounce state shared across threads.
#[derive(Debug, Clone, Copy)]
struct SyncDebounceState<S: Copy> {
    last_apply: Option<Instant>,
    pending: Option<S>,
    generation: u64,
    applying: bool,
}

struct ApplyGuard<'a, S: Copy> {
    state: &'a Mutex<SyncDebounceState<S>>,
    completed: bool,
}

impl<S: Copy> Drop for ApplyGuard<'_, S> {
    fn drop(&mut self) {
        if !self.completed {
            unpoison(self.state.lock()).applying = false;
        }
    }
}

/// Debounced surface reconfiguration; safe to share across threads.
///
/// The `apply` closures run outside the lock and return false when the
/// reconfigure could not land; the size is then stashed for a later
/// attempt instead of being lost.
#[derive(Debug)]
pub struct SyncResizeDebounce<S: Copy + Send> {
    interval: Duration,
    /// Lock-free fast-path flag mirroring `state.pending.is_some()`.
    /// All mutations happen under `self.state` so idle `poll` ticks skip
    /// both `Instant::now()` and the mutex lock.
    has_pending: AtomicBool,
    state: Mutex<SyncDebounceState<S>>,
}

impl<S: Copy + Send> SyncResizeDebounce<S> {
    /// Create a debounce policy with an explicit interval.
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            has_pending: AtomicBool::new(false),
            state: Mutex::new(SyncDebounceState {
                last_apply: None,
                pending: None,
                generation: 0,
                applying: false,
            }),
        }
    }

    /// Submit the newest host size. Applies it immediately unless inside
    /// the debounce window, another apply is in flight, or the apply fails,
    /// in which case it is stashed as pending.
    pub fn submit(&self, size: S, apply: impl FnOnce(S) -> bool) {
        let mut state = unpoison(self.state.lock());
        state.generation = state.generation.wrapping_add(1);
        state.pending = Some(size);
        self.has_pending.store(true, Ordering::Release);
        drop(state);
        self.poll(apply);
    }

    /// Apply a stashed size ahead of drawing, when the debounce window
    /// has elapsed. A no-op without a pending size.
    pub fn poll(&self, apply: impl FnOnce(S) -> bool) {
        if !self.has_pending.load(Ordering::Acquire) {
            return;
        }
        let now = Instant::now();
        let (size, claimed_gen) = {
            let mut state = unpoison(self.state.lock());
            if state.applying {
                return;
            }
            let Some(size) = state.pending else {
                self.has_pending.store(false, Ordering::Release);
                return;
            };
            if state
                .last_apply
                .is_some_and(|last| now.duration_since(last) < self.interval)
            {
                return;
            }
            state.pending = None;
            self.has_pending.store(false, Ordering::Release);
            state.applying = true;
            (size, state.generation)
        };

        let mut guard = ApplyGuard {
            state: &self.state,
            completed: false,
        };
        let applied = apply(size);
        guard.completed = true;

        let mut state = unpoison(self.state.lock());
        state.applying = false;
        if applied {
            state.last_apply = Some(now);
        } else if state.generation == claimed_gen && state.pending.is_none() {
            state.pending = Some(size);
            self.has_pending.store(true, Ordering::Release);
        }
    }

    /// Newest size still waiting for the window to elapse, if any.
    #[must_use]
    pub fn pending(&self) -> Option<S> {
        if !self.has_pending.load(Ordering::Acquire) {
            return None;
        }
        unpoison(self.state.lock()).pending
    }
}

impl<S: Copy + Send> Default for SyncResizeDebounce<S> {
    fn default() -> Self {
        Self::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn overdrive_is_coalesced_and_counted() {
        let throttle = SyncFrameThrottle::default();
        let start = Instant::now();
        assert!(throttle.claim_at(start));
        assert!(!throttle.claim_at(start));
        assert!(!throttle.claim_at(start + DEFAULT_FRAME_MIN_INTERVAL / 2));
        assert_eq!(throttle.coalesced(), 2);
        assert!(throttle.claim_at(start + DEFAULT_FRAME_MIN_INTERVAL));
        assert_eq!(throttle.coalesced(), 2);
    }

    #[test]
    fn zero_and_max_intervals_behave_without_overflow() {
        let zero = SyncFrameThrottle::new(Duration::ZERO);
        assert!(zero.should_forward());
        assert!(zero.should_forward());
        assert_eq!(zero.coalesced(), 0);

        let max = SyncFrameThrottle::new(Duration::MAX);
        assert!(max.should_forward());
        assert!(!max.should_forward());
        assert_eq!(max.coalesced(), 1);
    }

    #[test]
    fn ticks_are_conserved_across_threads() {
        let throttle = Arc::new(SyncFrameThrottle::default());
        let forwarded = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let throttle = Arc::clone(&throttle);
            let forwarded = Arc::clone(&forwarded);
            handles.push(std::thread::spawn(move || {
                for _ in 0..100 {
                    if throttle.should_forward() {
                        forwarded.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker panicked");
        }
        assert_eq!(
            forwarded.load(Ordering::Relaxed) + throttle.coalesced(),
            800
        );
    }

    #[test]
    fn rapid_submit_stashes_newest_until_window_elapses() {
        let debounce = SyncResizeDebounce::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL);
        debounce.submit((800u32, 600u32), |_| false);
        debounce.submit((1024u32, 768u32), |_| false);
        assert_eq!(debounce.pending(), Some((1024u32, 768u32)));
    }

    #[test]
    fn poll_applies_pending_once_window_elapsed() {
        let debounce = SyncResizeDebounce::new(Duration::ZERO);
        debounce.submit(1u32, |_| false);
        assert_eq!(debounce.pending(), Some(1u32));
        let applied = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&applied);
        debounce.poll(|size| {
            *unpoison(capture.lock()) = Some(size);
            true
        });
        assert_eq!(*unpoison(applied.lock()), Some(1u32));
        assert_eq!(debounce.pending(), None);
    }

    #[test]
    fn concurrent_submits_keep_exactly_one_pending_size() {
        let debounce = Arc::new(SyncResizeDebounce::new(Duration::from_secs(60)));
        let mut handles = Vec::new();
        for id in 0..8u32 {
            let debounce = Arc::clone(&debounce);
            handles.push(std::thread::spawn(move || {
                debounce.submit(id, |_| false);
            }));
        }
        for handle in handles {
            handle.join().expect("worker panicked");
        }
        // All submits were stashed; exactly one (the last writer's) remains.
        assert!(debounce.pending().is_some_and(|id| id < 8));
    }

    #[test]
    fn failed_apply_does_not_record_timestamp_or_clobber_newer_pending() {
        // Use a huge debounce window: a failed apply must NOT start the
        // debounce cooldown, so an immediate retry can succeed.
        let debounce = Arc::new(SyncResizeDebounce::new(Duration::from_secs(60)));
        debounce.submit(100u32, |_| false);
        assert_eq!(debounce.pending(), Some(100));

        let applied = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&applied);
        debounce.submit(200u32, |size| {
            *unpoison(capture.lock()) = Some(size);
            true
        });
        assert_eq!(*unpoison(applied.lock()), Some(200));
        assert_eq!(debounce.pending(), None);

        // Also verify reentrant/concurrent submit during a failing apply
        // preserves the newer size rather than clobbering it with the old one.
        let debounce2 = SyncResizeDebounce::new(Duration::ZERO);
        let applied2 = Arc::new(Mutex::new(0u32));
        debounce2.submit(200u32, |_| {
            debounce2.submit(300u32, |size| {
                *unpoison(applied2.lock()) = size;
                true
            });
            false
        });
        assert_eq!(debounce2.pending(), Some(300));
        let capture2 = Arc::clone(&applied2);
        debounce2.poll(|size| {
            *unpoison(capture2.lock()) = size;
            true
        });
        assert_eq!(*unpoison(applied2.lock()), 300);
        assert_eq!(debounce2.pending(), None);
    }

    #[test]
    fn idle_poll_fast_path_tracks_pending_flag() {
        let debounce = SyncResizeDebounce::<u32>::new(Duration::ZERO);
        assert!(!debounce.has_pending.load(Ordering::Acquire));
        debounce.poll(|_| unreachable!("idle poll must not invoke apply"));
        assert!(!debounce.has_pending.load(Ordering::Acquire));

        debounce.submit(42, |_| false);
        assert!(debounce.has_pending.load(Ordering::Acquire));
        assert_eq!(debounce.pending(), Some(42));

        let mut seen = None;
        debounce.poll(|size| {
            seen = Some(size);
            true
        });
        assert_eq!(seen, Some(42));
        assert!(!debounce.has_pending.load(Ordering::Acquire));
        assert_eq!(debounce.pending(), None);
    }
}
