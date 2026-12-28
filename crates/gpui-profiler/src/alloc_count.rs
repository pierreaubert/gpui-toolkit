//! Allocation counting API.
//!
//! This module is always compiled. When the `global-allocator` feature is
//! enabled it reads from the counting global allocator; otherwise it returns
//! zeros so instrumented callers do not need conditional compilation.
//! Budget checks fail closed when the counting allocator is disabled.
//!
//! `AllocProbe::sample` returns the delta since the last sample/reset; it does
//! not print anything. Callers are expected to surface the delta in their own
//! UI or logging.
//!
//! Every sample carries its caller-supplied label: [`AllocProbe::sample`]
//! remembers it for [`AllocProbe::last_label`], and
//! [`AllocProbe::sample_labeled`] returns it alongside the delta so named
//! series can be exported with [`samples_to_csv`] or
//! [`samples_to_chrome_trace`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::ThreadId;

/// A point-in-time snapshot of allocation counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AllocSnapshot {
    /// Bytes allocated since the counting allocator was installed.
    pub bytes: usize,
    /// Allocation calls since the counting allocator was installed.
    ///
    /// This folds plain allocations and reallocations together; use
    /// [`AllocSnapshot::reallocs`] and [`AllocSnapshot::allocs`] to tell them
    /// apart.
    pub count: usize,
    /// Reallocation calls since the counting allocator was installed.
    ///
    /// Always `<= count`. Split out so growth-driven reallocations (for
    /// example `Vec` regrowth) can be distinguished from fresh allocations.
    pub reallocs: usize,
}

/// A named upper bound for allocations in a warmed-up operation.
///
/// Budgets make allocation expectations executable instead of leaving them as
/// benchmark comments. Callers should warm caches and reserve reusable buffers
/// before taking the starting snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationBudget {
    /// Stable operation name used in assertion failures and QA reports.
    pub operation: &'static str,
    /// Maximum allocation/reallocation calls allowed by the operation.
    pub max_count: usize,
    /// Maximum newly allocated bytes allowed by the operation.
    pub max_bytes: usize,
}

impl AllocationBudget {
    /// Require a fully allocation-free steady-state operation.
    pub const fn zero(operation: &'static str) -> Self {
        Self {
            operation,
            max_count: 0,
            max_bytes: 0,
        }
    }

    /// Construct an explicit allocation budget.
    pub const fn new(operation: &'static str, max_count: usize, max_bytes: usize) -> Self {
        Self {
            operation,
            max_count,
            max_bytes,
        }
    }

    /// Return whether an instrumented allocation delta is within this budget.
    ///
    /// Returns false when `global-allocator` is disabled because a zero
    /// snapshot then does not represent a measurement.
    pub const fn contains(self, measured: AllocSnapshot) -> bool {
        cfg!(feature = "global-allocator")
            && measured.count <= self.max_count
            && measured.bytes <= self.max_bytes
    }

    /// Assert that a measured allocation delta is within this budget.
    #[track_caller]
    pub fn assert_contains(self, measured: AllocSnapshot) {
        #[cfg(not(feature = "global-allocator"))]
        {
            let _ = measured;
            panic!(
                "allocation budget '{}' cannot be checked: enable the global-allocator feature",
                self.operation
            );
        }
        #[cfg(feature = "global-allocator")]
        assert!(
            self.contains(measured),
            "allocation budget '{}' exceeded: measured {} calls/{} bytes, allowed {} calls/{} bytes",
            self.operation,
            measured.count,
            measured.bytes,
            self.max_count,
            self.max_bytes
        );
    }
}

impl AllocSnapshot {
    /// Capture the current allocation counters.
    ///
    /// Returns zeros when the `global-allocator` feature is disabled.
    pub fn now() -> Self {
        #[cfg(feature = "global-allocator")]
        {
            Self::from_stats(crate::global::GLOBAL.stats())
        }
        #[cfg(not(feature = "global-allocator"))]
        {
            Self::default()
        }
    }

    /// Number of plain (non-reallocation) calls in this snapshot or delta.
    ///
    /// Computed as `count - reallocs`, saturating at zero so mixed
    /// snapshot/delta arithmetic cannot underflow.
    #[must_use]
    pub const fn allocs(self) -> usize {
        self.count.saturating_sub(self.reallocs)
    }

    #[cfg(feature = "global-allocator")]
    fn from_stats(stats: stats_alloc::Stats) -> Self {
        // stats_alloc already includes positive realloc growth in
        // `bytes_allocated`; `bytes_reallocated` is the net diagnostic delta.
        Self {
            bytes: stats.bytes_allocated,
            count: stats.allocations.saturating_add(stats.reallocations),
            reallocs: stats.reallocations,
        }
    }

    /// Difference between two snapshots, saturating at zero per field.
    const fn delta_between(now: Self, baseline: Self) -> Self {
        Self {
            bytes: now.bytes.saturating_sub(baseline.bytes),
            count: now.count.saturating_sub(baseline.count),
            reallocs: now.reallocs.saturating_sub(baseline.reallocs),
        }
    }

    /// Difference between two snapshots.
    pub fn delta_since(start: Self) -> Self {
        let now = Self::now();
        Self::delta_between(now, start)
    }
}
/// An allocation delta tagged with the caller-supplied sample label.
///
/// Returned by [`AllocProbe::sample_labeled`] and
/// [`ThreadAllocProbe::sample_labeled`]; see [`samples_to_csv`] and
/// [`samples_to_chrome_trace`] for export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabeledAllocSample {
    /// Label passed to `sample` / `sample_labeled`.
    pub label: &'static str,
    /// Allocation delta since the previous sample or reset.
    pub snapshot: AllocSnapshot,
}

/// Render labeled samples as CSV with the header
/// `label,bytes,count,allocs,reallocs`.
///
/// Fields containing `,`, `"`, or line breaks are quoted per RFC 4180. An
/// empty series renders as the header line alone.
#[must_use]
pub fn samples_to_csv(samples: &[LabeledAllocSample]) -> String {
    const HEADER: &str = "label,bytes,count,allocs,reallocs\n";
    let mut out = String::with_capacity(HEADER.len() + samples.len().saturating_mul(48));
    out.push_str(HEADER);
    for sample in samples {
        write_csv_field(&mut out, sample.label);
        let _ = writeln!(
            out,
            ",{},{},{},{}",
            sample.snapshot.bytes,
            sample.snapshot.count,
            sample.snapshot.allocs(),
            sample.snapshot.reallocs
        );
    }
    out
}

/// Render labeled samples as a Chrome-Trace/Perfetto JSON array of complete
/// (`ph: "X"`) events, one per sample.
///
/// The probe records cumulative counters rather than wall time, so `ts` is the
/// sample index (ordering only, in microseconds) and `dur` is zero; the
/// measured `bytes`, `count`, `allocs`, and `reallocs` travel in `args`. An
/// empty series renders as `[]`.
#[must_use]
pub fn samples_to_chrome_trace(samples: &[LabeledAllocSample]) -> String {
    let mut out = String::with_capacity(2 + samples.len().saturating_mul(128));
    out.push('[');
    for (index, sample) in samples.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":\"");
        write_json_escaped(&mut out, sample.label);
        let _ = write!(
            out,
            "\",\"cat\":\"alloc\",\"ph\":\"X\",\"pid\":1,\"tid\":0,\"ts\":{index},\
             \"dur\":0,\"args\":{{\"bytes\":{},\"count\":{},\"allocs\":{},\"reallocs\":{}}}}}",
            sample.snapshot.bytes,
            sample.snapshot.count,
            sample.snapshot.allocs(),
            sample.snapshot.reallocs
        );
    }
    out.push(']');
    out
}

fn write_csv_field(out: &mut String, field: &str) {
    if !field
        .bytes()
        .any(|b| matches!(b, b',' | b'"' | b'\n' | b'\r'))
    {
        out.push_str(field);
        return;
    }
    out.push('"');
    let mut chunk_start = 0usize;
    for (idx, &byte) in field.as_bytes().iter().enumerate() {
        if byte == b'"' {
            out.push_str(&field[chunk_start..=idx]);
            out.push('"');
            chunk_start = idx + 1;
        }
    }
    out.push_str(&field[chunk_start..]);
    out.push('"');
}

fn write_json_escaped(out: &mut String, value: &str) {
    if !value
        .bytes()
        .any(|b| b == b'"' || b == b'\\' || b < 0x20)
    {
        out.push_str(value);
        return;
    }
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
}

/// Helper for measuring allocations around a block of work.
///
/// When the `global-allocator` feature is enabled, `sample` returns the
/// allocation delta since the last sample/reset. When disabled, it is a
/// near-zero-cost shim that returns zeros but still records the label and
/// keeps the peak at zero, so label/export plumbing can be exercised without
/// the counting allocator.
pub struct AllocProbe {
    #[cfg(feature = "global-allocator")]
    baseline: AllocSnapshot,
    /// Most recent label passed to [`AllocProbe::sample`].
    last_label: Option<&'static str>,
    /// High-water mark of per-sample `bytes` deltas since creation or the
    /// last [`AllocProbe::reset_peak`] call. Survives [`AllocProbe::reset`].
    peak_bytes: usize,
}

impl Default for AllocProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl AllocProbe {
    /// Create a new probe with the current counter values as the baseline.
    pub fn new() -> Self {
        Self {
            #[cfg(feature = "global-allocator")]
            baseline: AllocSnapshot::now(),
            last_label: None,
            peak_bytes: 0,
        }
    }

    /// Reset the baseline to the current counter values.
    ///
    /// Does not clear the peak; call [`AllocProbe::reset_peak`] for that.
    pub fn reset(&mut self) {
        #[cfg(feature = "global-allocator")]
        {
            self.baseline = AllocSnapshot::now();
        }
    }

    /// Return the allocation delta since the last sample or reset.
    ///
    /// The returned `AllocSnapshot` contains the bytes and count allocated
    /// since the previous sample (or since the probe was created). The label
    /// is recorded for [`AllocProbe::last_label`] and
    /// [`AllocProbe::sample_labeled`]; the caller can display the delta in
    /// the UI or log it as desired.
    ///
    /// The label must be `'static` (a string literal at every in-repo call
    /// site) so recording it performs no allocation and never pollutes the
    /// counters being measured.
    pub fn sample(&mut self, label: &'static str) -> AllocSnapshot {
        self.last_label = Some(label);
        #[cfg(feature = "global-allocator")]
        {
            let now = AllocSnapshot::now();
            let delta = AllocSnapshot::delta_between(now, self.baseline);
            self.baseline = now;
            self.peak_bytes = self.peak_bytes.max(delta.bytes);
            delta
        }
        #[cfg(not(feature = "global-allocator"))]
        {
            AllocSnapshot::default()
        }
    }

    /// Return the allocation delta tagged with its label for named series.
    ///
    /// Equivalent to [`AllocProbe::sample`] plus the label, ready to collect
    /// and export with [`samples_to_csv`] or [`samples_to_chrome_trace`].
    pub fn sample_labeled(&mut self, label: &'static str) -> LabeledAllocSample {
        let snapshot = self.sample(label);
        LabeledAllocSample { label, snapshot }
    }

    /// Most recent label passed to [`AllocProbe::sample`], if any.
    #[must_use]
    pub const fn last_label(&self) -> Option<&'static str> {
        self.last_label
    }

    /// High-water mark of per-sample `bytes` deltas since creation or the
    /// last [`AllocProbe::reset_peak`] call.
    #[must_use]
    pub const fn peak_bytes(&self) -> usize {
        self.peak_bytes
    }

    /// Clear the high-water mark tracked by [`AllocProbe::peak_bytes`].
    pub fn reset_peak(&mut self) {
        self.peak_bytes = 0;
    }
}

fn lock_probe<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("allocation probe lock is poisoned")
}

#[derive(Debug, Clone, Copy, Default)]
struct ThreadProbeState {
    #[cfg(feature = "global-allocator")]
    baseline: Option<AllocSnapshot>,
    label: Option<&'static str>,
    #[cfg(feature = "global-allocator")]
    peak_bytes: usize,
}

type ThreadProbeMap = HashMap<ThreadId, ThreadProbeState>;

struct ThreadExitSentinel {
    entries: RefCell<Vec<(ThreadId, Weak<Mutex<ThreadProbeMap>>)>>,
}

impl Drop for ThreadExitSentinel {
    fn drop(&mut self) {
        let entries = self.entries.get_mut();
        for (thread_id, weak_state) in entries.drain(..) {
            if let Some(state) = weak_state.upgrade() {
                let mut guard = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.remove(&thread_id);
            }
        }
    }
}

thread_local! {
    static THREAD_EXIT_SENTINEL: ThreadExitSentinel = const {
        ThreadExitSentinel {
            entries: RefCell::new(Vec::new()),
        }
    };
}

fn register_thread_exit_sentinel(thread: ThreadId, state: &Arc<Mutex<ThreadProbeMap>>) {
    let weak = Arc::downgrade(state);
    let _ = THREAD_EXIT_SENTINEL.try_with(|sentinel| {
        let mut entries = sentinel.entries.borrow_mut();
        entries.retain(|(_, existing)| existing.strong_count() > 0);
        if !entries
            .iter()
            .any(|(id, existing)| *id == thread && existing.ptr_eq(&weak))
        {
            entries.push((thread, weak));
        }
    });
}

fn unregister_thread_exit_sentinel(thread: ThreadId, state: &Arc<Mutex<ThreadProbeMap>>) {
    let weak = Arc::downgrade(state);
    let _ = THREAD_EXIT_SENTINEL.try_with(|sentinel| {
        let mut entries = sentinel.entries.borrow_mut();
        entries.retain(|(id, existing)| {
            existing.strong_count() > 0 && !(*id == thread && existing.ptr_eq(&weak))
        });
    });
}

/// Per-thread allocation probe.
///
/// An `AllocProbe` baseline is per instance: sharing one across threads mixes
/// every thread's allocations into a single delta. `ThreadAllocProbe` is
/// `Sync` and keeps an independent baseline (plus label and peak) per calling
/// thread, so one instance can be shared while each thread measures its own
/// deltas.
///
/// The underlying counters are still process-wide: another thread allocating
/// between this thread's `reset` and `sample` inflates this thread's delta.
/// Treat deltas as regression signals rather than exact per-thread budgets.
/// The first `sample` on a thread behaves like a reset followed by a sample
/// and reports a zero delta.
///
/// Each participating thread registers a thread-local exit sentinel on initial
/// insertion so its entry is removed automatically when the thread exits.
/// Callers can also scope tracking explicitly with
/// [`ThreadAllocProbe::enter_thread`] or clear it eagerly with
/// [`ThreadAllocProbe::forget_current_thread`].
#[derive(Debug, Default)]
pub struct ThreadAllocProbe {
    state: Arc<Mutex<ThreadProbeMap>>,
}

/// RAII scope guard that clears the calling thread's probe entry on drop.
#[derive(Debug)]
pub struct ThreadAllocGuard<'a> {
    probe: &'a ThreadAllocProbe,
}

impl ThreadAllocGuard<'_> {
    /// Reset the guarded thread's baseline to the current counter values.
    pub fn reset(&self) {
        self.probe.reset();
    }

    /// Sample the guarded thread's allocation delta since its last sample or reset.
    pub fn sample(&self, label: &'static str) -> AllocSnapshot {
        self.probe.sample(label)
    }

    /// Return the guarded thread's delta tagged with its label.
    pub fn sample_labeled(&self, label: &'static str) -> LabeledAllocSample {
        self.probe.sample_labeled(label)
    }

    /// Label of the guarded thread's most recent sample, if any.
    #[must_use]
    pub fn last_label(&self) -> Option<&'static str> {
        self.probe.last_label()
    }

    /// High-water mark of the guarded thread's per-sample `bytes` deltas.
    #[must_use]
    pub fn peak_bytes(&self) -> usize {
        self.probe.peak_bytes()
    }

    /// Clear the guarded thread's high-water mark.
    pub fn reset_peak(&self) {
        self.probe.reset_peak();
    }
}

impl Drop for ThreadAllocGuard<'_> {
    fn drop(&mut self) {
        self.probe.forget_current_thread();
    }
}

impl ThreadAllocProbe {
    /// Create a new probe with empty per-thread state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enter a scoped measurement session for the calling thread.
    ///
    /// Resets the calling thread's baseline and removes its tracked state when
    /// the returned [`ThreadAllocGuard`] is dropped.
    #[must_use]
    pub fn enter_thread(&self) -> ThreadAllocGuard<'_> {
        self.reset();
        ThreadAllocGuard { probe: self }
    }

    /// Reset the calling thread's baseline to the current counter values.
    pub fn reset(&self) {
        #[cfg(feature = "global-allocator")]
        {
            let thread = std::thread::current().id();
            let mut state = lock_probe(&self.state);
            match state.entry(thread) {
                Entry::Occupied(mut occupied) => {
                    occupied.get_mut().baseline = Some(AllocSnapshot::now());
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(ThreadProbeState::default());
                    drop(state);
                    // Register exit cleanup only on initial insertion, then
                    // capture the baseline after both map growth and TLS
                    // setup so first-call bookkeeping does not pollute deltas.
                    register_thread_exit_sentinel(thread, &self.state);
                    let mut state = lock_probe(&self.state);
                    if let Some(entry) = state.get_mut(&thread) {
                        entry.baseline = Some(AllocSnapshot::now());
                    }
                }
            }
        }
    }

    /// Return the calling thread's allocation delta since its last sample or
    /// reset, recording `label` for [`ThreadAllocProbe::last_label`].
    pub fn sample(&self, label: &'static str) -> AllocSnapshot {
        #[cfg(feature = "global-allocator")]
        {
            // Snapshot counters before acquiring the probe lock so no internal
            // bookkeeping can pollute the delta being measured.
            let now = AllocSnapshot::now();
            let thread = std::thread::current().id();
            let mut state = lock_probe(&self.state);
            match state.entry(thread) {
                Entry::Occupied(mut occupied) => {
                    let entry = occupied.get_mut();
                    entry.label = Some(label);
                    if let Some(baseline) = entry.baseline {
                        let delta = AllocSnapshot::delta_between(now, baseline);
                        entry.peak_bytes = entry.peak_bytes.max(delta.bytes);
                        entry.baseline = Some(now);
                        delta
                    } else {
                        entry.baseline = Some(AllocSnapshot::now());
                        AllocSnapshot::default()
                    }
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(ThreadProbeState {
                        baseline: None,
                        label: Some(label),
                        peak_bytes: 0,
                    });
                    drop(state);
                    // First sample on this thread: register TLS cleanup and
                    // capture the baseline afterwards so map/TLS growth does
                    // not pollute the next sample.
                    register_thread_exit_sentinel(thread, &self.state);
                    let mut state = lock_probe(&self.state);
                    if let Some(entry) = state.get_mut(&thread) {
                        entry.baseline = Some(AllocSnapshot::now());
                    }
                    AllocSnapshot::default()
                }
            }
        }
        #[cfg(not(feature = "global-allocator"))]
        {
            let thread = std::thread::current().id();
            let mut state = lock_probe(&self.state);
            let is_new = match state.entry(thread) {
                Entry::Vacant(vacant) => {
                    vacant.insert(ThreadProbeState { label: Some(label) });
                    true
                }
                Entry::Occupied(mut occupied) => {
                    occupied.get_mut().label = Some(label);
                    false
                }
            };
            drop(state);
            if is_new {
                register_thread_exit_sentinel(thread, &self.state);
            }
            AllocSnapshot::default()
        }
    }

    /// Return the calling thread's delta tagged with its label.
    pub fn sample_labeled(&self, label: &'static str) -> LabeledAllocSample {
        let snapshot = self.sample(label);
        LabeledAllocSample { label, snapshot }
    }

    /// Label of the calling thread's most recent sample, if any.
    #[must_use]
    pub fn last_label(&self) -> Option<&'static str> {
        lock_probe(&self.state)
            .get(&std::thread::current().id())
            .and_then(|entry| entry.label)
    }

    /// High-water mark of the calling thread's per-sample `bytes` deltas.
    #[must_use]
    pub fn peak_bytes(&self) -> usize {
        #[cfg(feature = "global-allocator")]
        {
            lock_probe(&self.state)
                .get(&std::thread::current().id())
                .map_or(0, |entry| entry.peak_bytes)
        }
        #[cfg(not(feature = "global-allocator"))]
        {
            0
        }
    }

    /// Clear the calling thread's high-water mark.
    pub fn reset_peak(&self) {
        #[cfg(feature = "global-allocator")]
        {
            if let Some(entry) = lock_probe(&self.state).get_mut(&std::thread::current().id()) {
                entry.peak_bytes = 0;
            }
        }
    }

    /// Drop every trace of the calling thread (baseline, label, peak).
    ///
    /// Thread exit also removes the calling thread's entry automatically via a
    /// thread-local sentinel; this method lets long-lived threads clear their
    /// entry eagerly. The next `sample` on this thread starts over as a first
    /// sample (zero delta).
    pub fn forget_current_thread(&self) {
        let thread = std::thread::current().id();
        lock_probe(&self.state).remove(&thread);
        unregister_thread_exit_sentinel(thread, &self.state);
    }

    /// Number of threads with retained state in this probe.
    ///
    /// Shrinks automatically as participating threads exit or call
    /// [`ThreadAllocProbe::forget_current_thread`] (or drop a
    /// [`ThreadAllocGuard`]).
    #[must_use]
    pub fn tracked_thread_count(&self) -> usize {
        lock_probe(&self.state).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Allocation counters are process-wide, so tests that measure exact
    // deltas and tests that allocate must not run concurrently (see the
    // allocation-contract template in README.md). Every test below holds
    // this lock; poisoning is ignored because `should_panic` tests panic
    // while holding it.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_lock() -> MutexGuard<'static, ()> {
        TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn labeled(
        label: &'static str,
        bytes: usize,
        count: usize,
        reallocs: usize,
    ) -> LabeledAllocSample {
        LabeledAllocSample {
            label,
            snapshot: AllocSnapshot {
                bytes,
                count,
                reallocs,
            },
        }
    }

    #[test]
    fn probe_api_compiles_and_returns_snapshot() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        let delta = probe.sample("test");
        assert_eq!(delta.count, 0);
    }

    #[test]
    fn probe_default_is_equivalent_to_new() {
        let _guard = test_lock();
        let probe = AllocProbe::default();
        let _ = probe;
    }

    #[test]
    fn probe_reset_can_be_called() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        probe.reset();
        let _ = probe.sample("after-reset");
    }

    #[test]
    fn probe_records_sample_label() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        assert_eq!(probe.last_label(), None);
        let _ = probe.sample("render");
        assert_eq!(probe.last_label(), Some("render"));
        let labeled_sample = probe.sample_labeled("input");
        assert_eq!(labeled_sample.label, "input");
        assert_eq!(probe.last_label(), Some("input"));
    }

    #[test]
    fn peak_tracks_max_sample_bytes_and_resets() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        assert_eq!(probe.peak_bytes(), 0);
        let delta = probe.sample("first");
        assert!(probe.peak_bytes() >= delta.bytes);
        probe.reset();
        // The peak is a high-water mark: a baseline reset must not clear it.
        assert!(probe.peak_bytes() >= delta.bytes);
        probe.reset_peak();
        assert_eq!(probe.peak_bytes(), 0);
    }

    #[test]
    fn snapshot_allocs_excludes_reallocs() {
        let _guard = test_lock();
        let snapshot = AllocSnapshot {
            bytes: 96,
            count: 5,
            reallocs: 2,
        };
        assert_eq!(snapshot.allocs(), 3);
        let saturated = AllocSnapshot {
            bytes: 0,
            count: 1,
            reallocs: 9,
        };
        assert_eq!(saturated.allocs(), 0);
    }

    #[cfg(not(feature = "global-allocator"))]
    #[test]
    fn snapshot_now_without_global_allocator_is_zero() {
        let _guard = test_lock();
        let snapshot = AllocSnapshot::now();
        assert_eq!(snapshot, AllocSnapshot::default());
    }

    #[cfg(not(feature = "global-allocator"))]
    #[test]
    fn delta_since_without_counters_reports_zeros() {
        let _guard = test_lock();
        let delta = AllocSnapshot::delta_since(AllocSnapshot {
            bytes: 3,
            count: 5,
            reallocs: 2,
        });
        assert_eq!(delta, AllocSnapshot::default());
    }

    #[test]
    fn snapshot_delta_since_computes_difference() {
        let _guard = test_lock();
        let start = AllocSnapshot {
            bytes: 3,
            count: 5,
            reallocs: 1,
        };
        let delta = AllocSnapshot::delta_since(start);
        let now = AllocSnapshot::now();
        assert_eq!(delta.bytes, now.bytes.saturating_sub(start.bytes));
        assert_eq!(delta.count, now.count.saturating_sub(start.count));
        assert_eq!(delta.reallocs, now.reallocs.saturating_sub(start.reallocs));
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn snapshot_does_not_double_count_reallocation_growth() {
        let _guard = test_lock();
        let snapshot = AllocSnapshot::from_stats(stats_alloc::Stats {
            allocations: 3,
            deallocations: 1,
            reallocations: 2,
            bytes_allocated: 96,
            bytes_deallocated: 16,
            bytes_reallocated: 64,
        });

        assert_eq!(snapshot.bytes, 96);
        assert_eq!(snapshot.count, 5);
        assert_eq!(snapshot.reallocs, 2);
        assert_eq!(snapshot.allocs(), 3);
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn allocation_budget_accepts_values_at_or_below_limits() {
        let _guard = test_lock();
        let budget = AllocationBudget::new("render", 2, 128);
        assert!(budget.contains(AllocSnapshot {
            count: 2,
            bytes: 128,
            reallocs: 0,
        }));
        assert!(budget.contains(AllocSnapshot {
            count: 1,
            bytes: 64,
            reallocs: 1,
        }));
    }

    #[test]
    fn allocation_budget_rejects_either_limit_exceeding() {
        let _guard = test_lock();
        let budget = AllocationBudget::new("render", 2, 128);
        assert!(!budget.contains(AllocSnapshot {
            count: 3,
            bytes: 64,
            reallocs: 0,
        }));
        assert!(!budget.contains(AllocSnapshot {
            count: 1,
            bytes: 129,
            reallocs: 0,
        }));
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    #[should_panic(expected = "allocation budget 'steady-state' exceeded")]
    fn allocation_budget_assertion_names_the_operation() {
        let _guard = test_lock();
        AllocationBudget::zero("steady-state").assert_contains(AllocSnapshot {
            count: 1,
            bytes: 8,
            reallocs: 0,
        });
    }

    #[cfg(not(feature = "global-allocator"))]
    #[test]
    fn disabled_allocation_counter_cannot_pass_a_budget() {
        assert!(!AllocationBudget::zero("render").contains(AllocSnapshot::now()));
    }

    #[cfg(not(feature = "global-allocator"))]
    #[test]
    #[should_panic(expected = "cannot be checked: enable the global-allocator feature")]
    fn disabled_counter_reports_missing_instrumentation() {
        AllocationBudget::zero("render").assert_contains(AllocSnapshot::now());
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn allocation_budget_observes_positive_control() {
        let _guard = test_lock();
        let start = AllocSnapshot::now();
        let allocated = std::hint::black_box(vec![0_u8; 4096]);
        let delta = AllocSnapshot::delta_since(start);
        assert!(!AllocationBudget::zero("positive control").contains(delta));
        assert!(delta.count >= 1 && delta.bytes >= 4096);
        std::hint::black_box(allocated);
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn probe_detects_allocations() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        let mut values = Vec::new();
        for i in 0..100 {
            values.push(i);
        }
        let _ = values;
        let delta = probe.sample("test");
        assert!(delta.count > 0, "expected at least one allocation");
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn probe_peak_records_allocating_sample() {
        let _guard = test_lock();
        let mut probe = AllocProbe::new();
        probe.reset_peak();
        let mut values = Vec::new();
        for i in 0..100 {
            values.push(i);
        }
        std::hint::black_box(values);
        let delta = probe.sample("allocating");
        assert!(delta.bytes > 0, "expected allocated bytes");
        assert_eq!(probe.peak_bytes(), delta.bytes);
    }

    #[test]
    fn csv_export_matches_expected_output() {
        let _guard = test_lock();
        let samples = vec![
            labeled("render", 128, 2, 0),
            labeled("input", 64, 3, 2),
            labeled("weird,label\"q", 0, 0, 0),
        ];
        assert_eq!(
            samples_to_csv(&samples),
            "label,bytes,count,allocs,reallocs\n\
             render,128,2,2,0\n\
             input,64,3,1,2\n\
             \"weird,label\"\"q\",0,0,0,0\n"
        );
    }

    #[test]
    fn csv_export_of_empty_series_is_header_only() {
        let _guard = test_lock();
        assert_eq!(samples_to_csv(&[]), "label,bytes,count,allocs,reallocs\n");
    }

    #[test]
    fn chrome_trace_export_matches_expected_output() {
        let _guard = test_lock();
        let samples = vec![labeled("render", 128, 2, 0)];
        assert_eq!(
            samples_to_chrome_trace(&samples),
            "[{\"name\":\"render\",\"cat\":\"alloc\",\"ph\":\"X\",\"pid\":1,\"tid\":0,\
             \"ts\":0,\"dur\":0,\"args\":{\"bytes\":128,\"count\":2,\
             \"allocs\":2,\"reallocs\":0}}]"
        );
    }

    #[test]
    fn chrome_trace_export_escapes_labels_and_handles_empty_series() {
        let _guard = test_lock();
        assert_eq!(samples_to_chrome_trace(&[]), "[]");
        let samples = vec![labeled("a\"b\\c", 1, 1, 0)];
        let trace = samples_to_chrome_trace(&samples);
        assert!(
            trace.contains("\"name\":\"a\\\"b\\\\c\""),
            "label must be JSON-escaped: {trace}"
        );
    }

    #[test]
    fn thread_probe_forget_releases_thread_state() {
        let _guard = test_lock();
        let probe = std::sync::Arc::new(ThreadAllocProbe::new());
        let worker = {
            let probe = std::sync::Arc::clone(&probe);
            std::thread::spawn(move || {
                probe.sample("worker");
                probe.forget_current_thread();
            })
        };
        worker.join().unwrap();
        assert_eq!(probe.tracked_thread_count(), 0);

        // A live worker thread keeps its entry while alive, and forgetting from
        // the calling thread does not evict that live worker's entry.
        let ready = std::sync::Arc::new(std::sync::Barrier::new(2));
        let done = std::sync::Arc::new(std::sync::Barrier::new(2));
        let live_worker = {
            let probe = std::sync::Arc::clone(&probe);
            let ready = std::sync::Arc::clone(&ready);
            let done = std::sync::Arc::clone(&done);
            std::thread::spawn(move || {
                probe.sample("live-worker");
                ready.wait();
                done.wait();
            })
        };
        ready.wait();
        assert_eq!(probe.tracked_thread_count(), 1);
        probe.forget_current_thread();
        assert_eq!(probe.tracked_thread_count(), 1);
        done.wait();
        live_worker.join().unwrap();
        assert_eq!(probe.tracked_thread_count(), 0);
    }

    #[test]
    fn thread_probe_auto_cleans_exited_worker_threads() {
        let _guard = test_lock();
        let probe = std::sync::Arc::new(ThreadAllocProbe::new());
        let handles: Vec<_> = (0..16)
            .map(|_| {
                let probe = std::sync::Arc::clone(&probe);
                std::thread::spawn(move || {
                    probe.reset();
                    let _ = probe.sample("short-lived");
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(probe.tracked_thread_count(), 0);
    }

    #[test]
    fn thread_alloc_guard_forgets_on_drop() {
        let _guard = test_lock();
        let probe = ThreadAllocProbe::new();
        let guard = probe.enter_thread();
        let _ = guard.sample("scoped");
        assert_eq!(guard.last_label(), Some("scoped"));
        assert_eq!(probe.tracked_thread_count(), 1);
        drop(guard);
        assert_eq!(probe.tracked_thread_count(), 0);
    }

    #[test]
    fn thread_probe_is_sync_and_tracks_labels_per_thread() {
        let _guard = test_lock();
        fn assert_sync<T: Sync>() {}
        assert_sync::<ThreadAllocProbe>();

        let probe = ThreadAllocProbe::new();
        assert_eq!(probe.last_label(), None);
        assert_eq!(probe.peak_bytes(), 0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                probe.reset();
                let _ = probe.sample("worker-a");
                assert_eq!(probe.last_label(), Some("worker-a"));
            });
            scope.spawn(|| {
                probe.reset();
                let labeled_sample = probe.sample_labeled("worker-b");
                assert_eq!(labeled_sample.label, "worker-b");
                assert_eq!(probe.last_label(), Some("worker-b"));
            });
        });
        // Labels are per thread: the main thread never sampled.
        assert_eq!(probe.last_label(), None);
        assert_eq!(probe.peak_bytes(), 0);
        probe.reset_peak();
    }

    #[test]
    fn exporters_escape_control_chars_and_multiple_samples() {
        let _guard = test_lock();
        let samples = vec![
            labeled("line1\nline2", 10, 1, 0),
            labeled("ctrl\x07\t\r", 20, 2, 1),
        ];
        assert_eq!(
            samples_to_csv(&samples),
            "label,bytes,count,allocs,reallocs\n\
             \"line1\nline2\",10,1,1,0\n\
             \"ctrl\x07\t\r\",20,2,1,1\n"
        );
        assert_eq!(
            samples_to_chrome_trace(&samples),
            "[{\"name\":\"line1\\nline2\",\"cat\":\"alloc\",\"ph\":\"X\",\"pid\":1,\"tid\":0,\
             \"ts\":0,\"dur\":0,\"args\":{\"bytes\":10,\"count\":1,\"allocs\":1,\"reallocs\":0}},\
             {\"name\":\"ctrl\\u0007\\t\\r\",\"cat\":\"alloc\",\"ph\":\"X\",\"pid\":1,\"tid\":0,\
             \"ts\":1,\"dur\":0,\"args\":{\"bytes\":20,\"count\":2,\"allocs\":1,\"reallocs\":1}}]"
        );
    }

    #[cfg(feature = "global-allocator")]
    #[test]
    fn thread_probe_reset_and_first_sample_do_not_self_pollute() {
        let _guard = test_lock();
        if std::env::var_os("CARGO_LLVM_COV").is_some() {
            return;
        }
        let probe = ThreadAllocProbe::new();
        probe.reset();
        let delta = probe.sample("after-reset");
        assert_eq!(
            delta,
            AllocSnapshot::default(),
            "reset() + zero-alloc work + sample() must not self-pollute"
        );

        let fresh = ThreadAllocProbe::new();
        let first = fresh.sample("first");
        assert_eq!(first, AllocSnapshot::default());
        let second = fresh.sample("second");
        assert_eq!(
            second,
            AllocSnapshot::default(),
            "first sample map growth must not pollute the following sample"
        );
    }
}
