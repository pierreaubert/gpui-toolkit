//! Debounced surface reconfiguration (contract §§5–6).
//!
//! Bounds, the native layer, and the GPUI resize callback track the
//! newest host size immediately; only the expensive surface reconfigure
//! is gated. A size that arrives inside the window is stashed and
//! applied from the next drawn frame, so the surface always converges
//! to the latest host size.

use std::cell::Cell;
use std::time::Duration;
use web_time::Instant;

/// Reference minimum interval between surface reconfigures.
///
/// Carried over from the `AUv3` baseline: 16 ms is roughly one 60 Hz
/// frame, so a host resize-drag reconfigures at most once per frame
/// while bounds already track the newest size. Lowering it risks GPU
/// `surface.configure` churn per resize event; raising it delays
/// visible convergence after the drag ends.
pub const DEFAULT_RESIZE_DEBOUNCE_INTERVAL: Duration = Duration::from_millis(16);

/// Debounce policy over a `Copy` size type; main-thread use only.
///
/// The `apply` closures return false when the reconfigure could not
/// land (no renderer yet, contended locks); the size is then stashed
/// for a later attempt instead of being lost.
#[derive(Debug)]
pub struct ResizeDebounce<S: Copy> {
    interval: Duration,
    last_apply: Cell<Option<Instant>>,
    pending: Cell<Option<S>>,
    /// True while an `apply` closure runs; a native resize can
    /// synchronously deliver a newer host size from inside it, and
    /// that re-entrant submit must queue instead of recursing.
    applying: Cell<bool>,
}

impl<S: Copy> ResizeDebounce<S> {
    /// Create a debounce policy with an explicit interval.
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_apply: Cell::new(None),
            pending: Cell::new(None),
            applying: Cell::new(false),
        }
    }

    /// Submit the newest host size. Applies it immediately unless inside
    /// the debounce window or the apply fails, in which case it is
    /// stashed as pending.
    pub fn submit(&self, size: S, apply: impl FnOnce(S) -> bool) {
        self.pending.set(Some(size));
        self.poll(apply);
    }

    /// Apply a stashed size ahead of drawing, when the debounce window
    /// has elapsed. A no-op without a pending size.
    pub fn poll(&self, apply: impl FnOnce(S) -> bool) {
        // A native resize can synchronously deliver a newer host size
        // from inside `apply`. Leave it queued until the current
        // apply returns; no borrow is held across the call, so the
        // re-entrant submit works and a panicking apply cannot wedge
        // the debounce (the guard resets on unwind).
        if self.applying.get() {
            return;
        }
        let Some(size) = self.pending.get() else {
            return;
        };
        let now = Instant::now();
        if self
            .last_apply
            .get()
            .is_some_and(|last| now.duration_since(last) < self.interval)
        {
            return;
        }
        self.pending.set(None);
        self.applying.set(true);
        struct ApplyGuard<'a> {
            applying: &'a Cell<bool>,
        }
        impl Drop for ApplyGuard<'_> {
            fn drop(&mut self) {
                self.applying.set(false);
            }
        }
        let applied = {
            let _guard = ApplyGuard {
                applying: &self.applying,
            };
            apply(size)
        };
        if applied {
            self.last_apply.set(Some(now));
        } else if self.pending.get().is_none() {
            self.pending.set(Some(size));
        }
    }

    /// Newest size still waiting for the window to elapse, if any.
    #[must_use]
    pub fn pending(&self) -> Option<S> {
        self.pending.get()
    }
}

impl<S: Copy> Default for ResizeDebounce<S> {
    fn default() -> Self {
        Self::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn reentrant_submit_during_apply_queues_the_newer_size() {
        // A native resize can deliver a newer size synchronously from
        // inside `apply`; it must queue (not recurse, not be lost).
        let debounce = Rc::new(ResizeDebounce::new(Duration::ZERO));
        let applied = Rc::new(RefCell::new(Vec::new()));
        let capture = Rc::clone(&applied);
        let debounce_in_apply = Rc::clone(&debounce);
        debounce.submit(1u32, move |size| {
            capture.borrow_mut().push(size);
            debounce_in_apply.submit(2u32, |_| true);
            true
        });
        assert_eq!(*applied.borrow(), vec![1]);
        assert_eq!(debounce.pending(), Some(2));
        let capture = Rc::clone(&applied);
        debounce.poll(move |size| {
            capture.borrow_mut().push(size);
            true
        });
        assert_eq!(*applied.borrow(), vec![1, 2]);
        assert_eq!(debounce.pending(), None);
    }

    #[test]
    fn rapid_submit_stashes_newest_until_window_elapses() {
        let debounce = ResizeDebounce::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL);
        // No renderer: applies cannot land, so the newest size is
        // stashed for the next frame.
        debounce.submit((800u32, 600u32), |_| false);
        debounce.submit((1024u32, 768u32), |_| false);
        assert_eq!(debounce.pending(), Some((1024u32, 768u32)));
    }

    #[test]
    fn applied_size_records_the_timestamp() {
        let debounce = ResizeDebounce::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL);
        let applied = Rc::new(RefCell::new(Vec::new()));
        let capture = Rc::clone(&applied);
        debounce.submit(1u32, |size| {
            capture.borrow_mut().push(size);
            true
        });
        // Inside the window now: stashed, not applied.
        debounce.submit(2u32, |_| {
            unreachable!("must not apply inside the window");
        });
        assert_eq!(&*applied.borrow(), &[1u32]);
        assert_eq!(debounce.pending(), Some(2u32));
    }

    #[test]
    fn poll_applies_pending_once_window_elapsed() {
        let debounce = ResizeDebounce::new(Duration::ZERO);
        // Zero interval: the window has always elapsed.
        debounce.submit(1u32, |_| false);
        assert_eq!(debounce.pending(), Some(1u32));
        let applied = Rc::new(Cell::new(None));
        let capture = Rc::clone(&applied);
        debounce.poll(|size| {
            capture.set(Some(size));
            true
        });
        assert_eq!(applied.get(), Some(1u32));
        assert_eq!(debounce.pending(), None);
    }

    #[test]
    fn poll_without_pending_is_a_noop() {
        let debounce = ResizeDebounce::<u32>::new(DEFAULT_RESIZE_DEBOUNCE_INTERVAL);
        debounce.poll(|_| {
            unreachable!("must not apply without a pending size");
        });
    }

    #[test]
    fn newer_success_supersedes_a_failed_resize() {
        let debounce = ResizeDebounce::new(Duration::ZERO);
        let applied = Cell::new(0);
        debounce.submit(200, |_| false);
        debounce.submit(300, |size| {
            applied.set(size);
            true
        });
        debounce.poll(|size| {
            applied.set(size);
            true
        });
        assert_eq!(applied.get(), 300);
    }

    #[test]
    fn newer_resize_during_a_failed_apply_survives() {
        let debounce = ResizeDebounce::new(Duration::ZERO);
        let applied = Cell::new(0);
        debounce.submit(200, |_| {
            debounce.submit(300, |size| {
                applied.set(size);
                true
            });
            false
        });
        debounce.poll(|size| {
            applied.set(size);
            true
        });
        assert_eq!(applied.get(), 300);
    }
}
