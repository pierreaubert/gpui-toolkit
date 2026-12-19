//! Realtime-safe meter bridge between the audio thread and meter UI.
//!
//! The audio (DSP) thread must never allocate, block on the UI thread, or
//! touch GPUI state. [`MeterFifo`] is a lock-free triple-buffered level/meter
//! frame store: the producer publishes fixed-size `&[f32]` frames into atomic
//! slots with a bounded copy, and the UI thread snapshots the latest published
//! frame into a caller-owned buffer it reuses across frames.
//!
//! Triple buffering (instead of a mutex around one buffer) means the
//! producer never waits on a UI-thread snapshot: it always owns a private
//! slot to write into, and publishing is a single atomic index exchange.
//! Each sample slot uses `AtomicU32` with `Relaxed` element stores/loads
//! synchronized by `AcqRel` slot-ownership transitions in [`FifoState`], so
//! the realtime audio writer is 100% lock-free with zero `unsafe`.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

const MAX_SLOTS: usize = 3;

/// Packed triple-buffer state: write index (bits 0-1), read index (bits 2-3),
/// shared/published index (bits 4-5), dirty flag (bit 6).
///
/// The three indices are always a permutation of `{0, 1, 2}`: the writer
/// exclusively owns `write`, the reader exclusively owns `read`, and they
/// only exchange ownership of `shared` through atomic transitions.
struct FifoState(AtomicU8);

impl FifoState {
    fn new() -> Self {
        // write = 0, read = 1, shared = 2, dirty = 0.
        Self(AtomicU8::new((1 << 2) | (2 << 4)))
    }

    #[inline]
    fn unpack(state: u8) -> (usize, usize, usize, bool) {
        (
            (state & 0b11) as usize,
            ((state >> 2) & 0b11) as usize,
            ((state >> 4) & 0b11) as usize,
            state & 0b0100_0000 != 0,
        )
    }

    #[inline]
    fn pack(write: usize, read: usize, shared: usize, dirty: bool) -> u8 {
        (write as u8) | ((read as u8) << 2) | ((shared as u8) << 4) | u8::from(dirty) << 6
    }

    /// Publish the just-written `write` slot, rotating it into `shared` and
    /// taking the previously shared slot as the next private write slot.
    fn publish(&self) {
        let _ = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                let (write, read, shared, _) = Self::unpack(state);
                Some(Self::pack(shared, read, write, true))
            });
    }

    /// Adopt the latest published slot as the private read slot when a new
    /// frame arrived since the last snapshot. Returns `(read_slot, fresh)`.
    fn acquire(&self) -> (usize, bool) {
        match self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                let (write, read, shared, dirty) = Self::unpack(state);
                dirty.then(|| Self::pack(write, shared, read, false))
            }) {
            Ok(prev) => {
                // `prev`'s `shared` slot just rotated into `read`.
                let (_, _, prev_shared, _) = Self::unpack(prev);
                (prev_shared, true)
            }
            Err(curr) => {
                let (_, read, _, _) = Self::unpack(curr);
                (read, false)
            }
        }
    }

    #[cfg(test)]
    fn indices(&self) -> (usize, usize, usize, bool) {
        Self::unpack(self.0.load(Ordering::Relaxed))
    }
}

fn unpoisoned<'a, T>(
    lock: Result<
        std::sync::MutexGuard<'a, T>,
        std::sync::PoisonError<std::sync::MutexGuard<'a, T>>,
    >,
) -> std::sync::MutexGuard<'a, T> {
    lock.unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct MeterFifoInner {
    slots: [Box<[AtomicU32]>; MAX_SLOTS],
    state: FifoState,
    channels: usize,
    /// Monotonic generation incremented on the consumer side whenever
    /// `acquire()` adopts a fresh frame. Never touched by `push_frame`.
    read_gen: AtomicU64,
    /// Consumer-side cached `Arc<[f32]>` paired with the `read_gen` it
    /// represents so `snapshot_shared` reuses the last `Arc<[f32]>` without
    /// allocating when no new frame has arrived. Never touched by `push_frame`.
    cached_shared: Mutex<(u64, Arc<[f32]>)>,
}

/// Triple-buffered audio level frame store shared between the DSP thread
/// and meter/spectrum UI.
///
/// Clone shares the same backing buffers (like `Arc`); hand one handle to
/// the audio callback and keep one on the UI side.
#[derive(Clone)]
pub struct MeterFifo {
    inner: Arc<MeterFifoInner>,
}

impl MeterFifo {
    /// Create a FIFO for `channels` meter channels. All slots are
    /// pre-sized so the audio thread never allocates after construction.
    pub fn new(channels: usize) -> Self {
        let initial_shared: Arc<[f32]> = Arc::from(vec![0.0_f32; channels]);
        Self {
            inner: Arc::new(MeterFifoInner {
                slots: std::array::from_fn(|_| {
                    (0..channels)
                        .map(|_| AtomicU32::new(0))
                        .collect::<Vec<_>>()
                        .into_boxed_slice()
                }),
                state: FifoState::new(),
                channels,
                read_gen: AtomicU64::new(0),
                cached_shared: Mutex::new((0, initial_shared)),
            }),
        }
    }

    /// Channel count fixed at construction.
    pub fn channels(&self) -> usize {
        self.inner.channels
    }

    /// Publish one frame from the audio thread.
    ///
    /// Copies `min(frame.len(), channels)` samples into the private write
    /// slot and publishes it. Never allocates, never takes a lock, and never
    /// blocks on the UI thread. Trailing channels beyond the frame are
    /// zeroed, so a short frame can never publish stale trailing values from
    /// an earlier frame that used the same slot (slots are reused
    /// round-robin).
    pub fn push_frame(&self, frame: &[f32]) {
        let state = self.inner.state.0.load(Ordering::Acquire);
        let (write, _, _, _) = FifoState::unpack(state);
        let slot = &self.inner.slots[write];
        for (dst, &src) in slot.iter().zip(frame.iter()) {
            dst.store(src.to_bits(), Ordering::Relaxed);
        }
        // Zero the tail the zip could not reach: the slot may still hold
        // samples from an earlier frame, which would be published as
        // fresh readings.
        let tail = frame.len().min(self.inner.channels);
        for dst in slot.iter().skip(tail) {
            dst.store(0, Ordering::Relaxed);
        }
        self.inner.state.publish();
    }

    fn copy_slot(&self, slot_index: usize, out: &mut [f32]) {
        let slot = &self.inner.slots[slot_index];
        for (dst, src) in out.iter_mut().zip(slot.iter()) {
            *dst = f32::from_bits(src.load(Ordering::Relaxed));
        }
    }

    fn snapshot_inner(&self, out: &mut Vec<f32>) -> (usize, bool) {
        let (read, fresh) = self.inner.state.acquire();
        if out.len() != self.inner.channels {
            out.resize(self.inner.channels, 0.0);
        }
        if fresh {
            self.copy_slot(read, out);
            self.inner.read_gen.fetch_add(1, Ordering::Relaxed);
        }
        (read, fresh)
    }

    /// Copy the latest published frame into `out`, growing it only when its
    /// capacity is insufficient (reuse the same `out` across frames to stay
    /// allocation-free).
    ///
    /// Returns `true` when a frame published since the previous snapshot was
    /// adopted; `false` means `out` still holds the previous contents.
    pub fn snapshot(&self, out: &mut Vec<f32>) -> bool {
        self.snapshot_inner(out).1
    }

    /// Snapshot into `scratch` and return a shared magnitude buffer ready for
    /// [`super::SpectrumElement::new`].
    ///
    /// When no new frame has been published since the previous snapshot, this
    /// reuses the cached `Arc<[f32]>` without allocating. A fresh `Arc<[f32]>`
    /// is only allocated when a new frame arrives.
    pub fn snapshot_shared(&self, scratch: &mut Vec<f32>) -> Arc<[f32]> {
        let (read, fresh) = self.snapshot_inner(scratch);
        let generation = self.inner.read_gen.load(Ordering::Relaxed);
        let mut cached = unpoisoned(self.inner.cached_shared.lock());
        if !fresh && cached.0 == generation {
            return Arc::clone(&cached.1);
        }
        if !fresh {
            // An earlier `snapshot()` call adopted a newer frame without
            // updating `cached_shared`; mirror the current read slot into
            // `scratch` so both `scratch` and the returned `Arc` stay current.
            self.copy_slot(read, scratch);
        }
        let shared: Arc<[f32]> = Arc::from(scratch.as_slice());
        *cached = (generation, Arc::clone(&shared));
        shared
    }
}

#[cfg(test)]
mod tests {
    use super::MeterFifo;

    #[test]
    fn new_slots_start_silent_with_distinct_indices() {
        let fifo = MeterFifo::new(2);
        assert_eq!(fifo.channels(), 2);
        let (write, read, shared, dirty) = fifo.inner.state.indices();
        assert!(!dirty);
        let mut sorted = [write, read, shared];
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2]);
    }

    #[test]
    fn snapshot_reports_freshness_and_reuses_buffer() {
        let fifo = MeterFifo::new(2);
        let mut scratch = Vec::new();

        assert!(!fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.0, 0.0]);

        fifo.push_frame(&[0.5, -12.0]);
        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.5, -12.0]);

        // No new frame: not fresh, contents preserved.
        assert!(!fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.5, -12.0]);

        // Latest frame wins when several land between snapshots.
        fifo.push_frame(&[0.1, 0.1]);
        fifo.push_frame(&[0.9, 0.8]);
        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.9, 0.8]);
    }

    #[test]
    fn frames_truncate_to_channel_count() {
        let fifo = MeterFifo::new(1);
        fifo.push_frame(&[0.7, 0.6, 0.5]);
        let mut scratch = Vec::new();
        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.7]);
    }

    // AQ-005 regression pin: a short frame must not publish stale trailing
    // channel values from an earlier frame that used the same slot.

    #[test]
    fn short_frames_do_not_publish_stale_slot_tail() {
        let fifo = MeterFifo::new(2);

        // Positive control: a full frame publishes exactly what was pushed.
        fifo.push_frame(&[0.1, 0.2]);
        let mut scratch = Vec::new();
        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![0.1, 0.2]);

        // Push two more full frames so every slot has been written with
        // non-zero values, then a short frame: whichever slot the write
        // index lands on, its tail holds a stale sample pre-fix.
        fifo.push_frame(&[0.3, 0.4]);
        fifo.push_frame(&[0.5, 0.6]);
        fifo.push_frame(&[0.8]);

        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(
            scratch,
            vec![0.8, 0.0],
            "the channel missing from the short frame must read as silence, not a stale value"
        );
    }

    #[test]
    fn snapshot_shared_yields_arc_magnitudes() {
        let fifo = MeterFifo::new(3);
        fifo.push_frame(&[-30.0, -12.0, -6.0]);
        let mut scratch = Vec::new();
        let shared = fifo.snapshot_shared(&mut scratch);
        assert_eq!(&*shared, &[-30.0_f32, -12.0, -6.0]);
    }

    #[test]
    fn snapshot_shared_reuses_arc_when_no_new_frame_arrived() {
        use std::sync::Arc;

        let fifo = MeterFifo::new(3);
        let mut scratch = Vec::new();

        // Initial silence reuses the pre-allocated Arc across consecutive reads.
        let s0 = fifo.snapshot_shared(&mut scratch);
        let s1 = fifo.snapshot_shared(&mut scratch);
        assert_eq!(&*s0, &[0.0_f32, 0.0, 0.0]);
        assert!(Arc::ptr_eq(&s0, &s1));

        // Fresh frame produces a new Arc, which is then reused until another frame arrives.
        fifo.push_frame(&[-20.0, -10.0, -3.0]);
        let s2 = fifo.snapshot_shared(&mut scratch);
        let s3 = fifo.snapshot_shared(&mut scratch);
        assert_eq!(&*s2, &[-20.0_f32, -10.0, -3.0]);
        assert!(!Arc::ptr_eq(&s0, &s2));
        assert!(Arc::ptr_eq(&s2, &s3));
    }

    #[test]
    fn snapshot_shared_stays_in_sync_after_direct_snapshot_call() {
        let fifo = MeterFifo::new(2);
        let mut scratch = Vec::new();

        // Direct `snapshot` consumes the dirty flag; a subsequent
        // `snapshot_shared` must still observe the latest acquired frame.
        fifo.push_frame(&[-15.0, -5.0]);
        assert!(fifo.snapshot(&mut scratch));
        assert_eq!(scratch, vec![-15.0, -5.0]);

        let mut other_scratch = Vec::new();
        let shared = fifo.snapshot_shared(&mut other_scratch);
        assert_eq!(&*shared, &[-15.0_f32, -5.0]);
        assert_eq!(other_scratch, vec![-15.0, -5.0]);
    }

    #[test]
    fn producer_and_consumer_agree_across_threads() {
        let fifo = MeterFifo::new(4);
        let producer = fifo.clone();
        let handle = std::thread::spawn(move || {
            for i in 0..200 {
                let level = i as f32 / 200.0;
                producer.push_frame(&[level, level, level, level]);
            }
        });
        let mut scratch = Vec::new();
        let mut last = 0.0_f32;
        while last < 199.0 / 200.0 {
            if fifo.snapshot(&mut scratch) {
                assert_eq!(scratch.len(), 4);
                assert!(scratch[0] >= last);
                assert!(scratch.iter().all(|v| v.is_finite()));
                last = scratch[0];
            }
        }
        handle.join().expect("producer thread");
    }
}
