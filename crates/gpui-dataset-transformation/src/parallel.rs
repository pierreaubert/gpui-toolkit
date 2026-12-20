//! Index-parallel map and work-stealing helpers for heavy filters.
//!
//! On native targets, work is split into fine-grained chunks claimed
//! dynamically through an `AtomicUsize` cursor across scoped threads.
//! Outputs are written directly into their target slots in a single
//! pre-allocated buffer (zero per-thread `Vec` copies), preserving exact
//! index order so parallel output is deterministic and bit-for-bit
//! identical to sequential execution. On wasm the same calls run
//! sequentially (no thread spawning without shared-memory atomics).

// Rust guideline compliant 2026-02-21

#[cfg(not(target_family = "wasm"))]
use std::mem::{ManuallyDrop, MaybeUninit};
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// Default minimum item count before spawning worker threads.
const DEFAULT_MIN_PARALLEL: usize = 4096;

#[cfg(not(target_family = "wasm"))]
struct UninitSlicePtr<T>(*mut MaybeUninit<T>);

// SAFETY: Workers claim disjoint chunk indices via an `AtomicUsize` cursor
// before writing to `ptr.add(index)`, so no two threads ever access the same
// slot. `T: Send` allows transferring initialized values back to the calling
// thread after `std::thread::scope` joins all workers.
#[cfg(not(target_family = "wasm"))]
unsafe impl<T: Send> Sync for UninitSlicePtr<T> {}

#[cfg(not(target_family = "wasm"))]
fn worker_count(len: usize, min_parallel: usize) -> usize {
    if len < min_parallel {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(len.max(1))
}

/// Maps `f` over `0..len`, preserving order in the output.
///
/// # Panics
///
/// Panics when a worker thread panics.
pub(crate) fn parallel_map<T, F>(len: usize, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync,
{
    parallel_map_with_min(len, DEFAULT_MIN_PARALLEL, f)
}

/// Maps `f` over `0..len` using dynamic work-stealing once `len >= min_parallel`.
///
/// Writes directly into a single pre-sized output buffer in index order
/// without intermediate per-thread allocations or double copying.
///
/// # Panics
///
/// Panics when a worker thread panics.
pub(crate) fn parallel_map_with_min<T, F>(len: usize, min_parallel: usize, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync,
{
    #[cfg(target_family = "wasm")]
    {
        let _ = min_parallel;
        (0..len).map(f).collect()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let threads = worker_count(len, min_parallel);
        if threads <= 1 {
            return (0..len).map(f).collect();
        }
        // Oversubscribe chunks (~8x threads) so uneven workloads steal cleanly
        // without excessive atomic traffic.
        let target_chunks = threads.saturating_mul(8).min(len);
        let chunk_size = len.div_ceil(target_chunks).max(1);
        let num_chunks = len.div_ceil(chunk_size);

        let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(len);
        buf.resize_with(len, MaybeUninit::uninit);
        let out_ptr = UninitSlicePtr(buf.as_mut_ptr());
        let next_chunk = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);

        std::thread::scope(|scope| {
            let f_ref = &f;
            let out_ref = &out_ptr;
            let cursor = &next_chunk;
            let done = &completed;
            let run_worker = move || {
                loop {
                    let chunk = cursor.fetch_add(1, Ordering::Relaxed);
                    if chunk >= num_chunks {
                        break;
                    }
                    let start = chunk * chunk_size;
                    let end = (start + chunk_size).min(len);
                    for index in start..end {
                        let value = f_ref(index);
                        // SAFETY: `chunk` is uniquely claimed from the monotonic
                        // `AtomicUsize` cursor, so `start..end` is disjoint across
                        // all workers and strictly within `0..len == buf.len()`.
                        let slot = unsafe { &mut *out_ref.0.add(index) };
                        slot.write(value);
                    }
                    done.fetch_add(end - start, Ordering::Relaxed);
                }
            };

            let mut handles = Vec::with_capacity(threads - 1);
            for _ in 1..threads {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                handle.join().expect("parallel worker panicked");
            }
        });

        debug_assert_eq!(completed.load(Ordering::Relaxed), len);
        let mut buf = ManuallyDrop::new(buf);
        let ptr = buf.as_mut_ptr().cast::<T>();
        let cap = buf.capacity();
        // SAFETY: All workers joined without panicking and initialized every
        // slot in `0..len` exactly once (`completed == len`). `ManuallyDrop`
        // prevents double-free, and `MaybeUninit<T>` has identical layout to `T`.
        unsafe { Vec::from_raw_parts(ptr, len, cap) }
    }
}

/// Maps `f` over contiguous index ranges using dynamic work-stealing,
/// returning chunk results in exact ascending range order.
///
/// # Panics
///
/// Panics when a worker thread panics.
pub(crate) fn parallel_ranges<T, F>(len: usize, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(std::ops::Range<usize>) -> T + Sync,
{
    #[cfg(target_family = "wasm")]
    {
        vec![f(0..len)]
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let threads = worker_count(len, DEFAULT_MIN_PARALLEL);
        if threads <= 1 {
            return vec![f(0..len)];
        }
        let target_chunks = threads.saturating_mul(4).min(len);
        let chunk_size = len.div_ceil(target_chunks).max(1);
        let num_chunks = len.div_ceil(chunk_size);

        let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(num_chunks);
        buf.resize_with(num_chunks, MaybeUninit::uninit);
        let out_ptr = UninitSlicePtr(buf.as_mut_ptr());
        let next_chunk = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);

        std::thread::scope(|scope| {
            let f_ref = &f;
            let out_ref = &out_ptr;
            let cursor = &next_chunk;
            let done = &completed;
            let run_worker = move || {
                loop {
                    let chunk = cursor.fetch_add(1, Ordering::Relaxed);
                    if chunk >= num_chunks {
                        break;
                    }
                    let start = chunk * chunk_size;
                    let end = (start + chunk_size).min(len);
                    let value = f_ref(start..end);
                    // SAFETY: `chunk` is uniquely claimed from the monotonic
                    // `AtomicUsize` cursor and `chunk < num_chunks == buf.len()`.
                    let slot = unsafe { &mut *out_ref.0.add(chunk) };
                    slot.write(value);
                    done.fetch_add(1, Ordering::Relaxed);
                }
            };

            let mut handles = Vec::with_capacity(threads - 1);
            for _ in 1..threads {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                handle.join().expect("parallel worker panicked");
            }
        });

        debug_assert_eq!(completed.load(Ordering::Relaxed), num_chunks);
        let mut buf = ManuallyDrop::new(buf);
        let ptr = buf.as_mut_ptr().cast::<T>();
        let cap = buf.capacity();
        // SAFETY: All workers joined without panicking and initialized every
        // slot in `0..num_chunks` exactly once. `ManuallyDrop` prevents
        // double-free, and `MaybeUninit<T>` has identical layout to `T`.
        unsafe { Vec::from_raw_parts(ptr, num_chunks, cap) }
    }
}

/// Folds chunks of `0..len` into one per-worker accumulator using dynamic
/// work-stealing, returning the worker accumulators.
///
/// Prefer this over [`parallel_ranges`] when each accumulator is large (such
/// as a per-point Jacobian array) so memory scales with thread count instead
/// of chunk count.
///
/// # Panics
///
/// Panics when a worker thread panics.
pub(crate) fn parallel_reduce_ranges<T, Init, Fold>(
    len: usize,
    min_parallel: usize,
    init: Init,
    fold: Fold,
) -> Vec<T>
where
    T: Send,
    Init: Fn() -> T + Sync,
    Fold: Fn(&mut T, std::ops::Range<usize>) + Sync,
{
    #[cfg(target_family = "wasm")]
    {
        let _ = min_parallel;
        let mut acc = init();
        fold(&mut acc, 0..len);
        vec![acc]
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let threads = worker_count(len, min_parallel);
        if threads <= 1 {
            let mut acc = init();
            fold(&mut acc, 0..len);
            return vec![acc];
        }
        let target_chunks = threads.saturating_mul(8).min(len);
        let chunk_size = len.div_ceil(target_chunks).max(1);
        let num_chunks = len.div_ceil(chunk_size);
        let next_chunk = AtomicUsize::new(0);

        let mut out = Vec::with_capacity(threads);
        std::thread::scope(|scope| {
            let init_ref = &init;
            let fold_ref = &fold;
            let cursor = &next_chunk;
            let run_worker = move || {
                let mut acc = init_ref();
                loop {
                    let chunk = cursor.fetch_add(1, Ordering::Relaxed);
                    if chunk >= num_chunks {
                        break;
                    }
                    let start = chunk * chunk_size;
                    let end = (start + chunk_size).min(len);
                    fold_ref(&mut acc, start..end);
                }
                acc
            };

            let mut handles = Vec::with_capacity(threads - 1);
            for _ in 1..threads {
                handles.push(scope.spawn(run_worker));
            }
            out.push(run_worker());
            for handle in handles {
                out.push(handle.join().expect("parallel worker panicked"));
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_map_preserves_order() {
        let values = parallel_map(10_000, |i| i * 2);
        assert_eq!(values.len(), 10_000);
        assert!(values.iter().enumerate().all(|(i, v)| *v == i * 2));
    }

    #[test]
    fn parallel_map_handles_uneven_drop_types_zst_and_empty() {
        assert!(parallel_map(0, |i| i).is_empty());

        let zst = parallel_map_with_min(500, 16, |_| ());
        assert_eq!(zst.len(), 500);

        // Non-Copy owned strings with skewed per-item work.
        let strings = parallel_map_with_min(512, 16, |i| {
            let extra = if i < 64 { i * 10 } else { 1 };
            format!("{i}:{extra}")
        });
        assert_eq!(strings.len(), 512);
        for (i, s) in strings.iter().enumerate() {
            let extra = if i < 64 { i * 10 } else { 1 };
            assert_eq!(s, &format!("{i}:{extra}"));
        }
    }

    #[test]
    fn parallel_ranges_cover_exact_ordered_partition() {
        let ranges = parallel_ranges(10_000, |r| r);
        let mut expected = 0;
        for range in ranges {
            assert_eq!(range.start, expected);
            assert!(range.end > range.start);
            expected = range.end;
        }
        assert_eq!(expected, 10_000);
    }

    #[test]
    fn parallel_reduce_ranges_covers_every_index_once() {
        let partials = parallel_reduce_ranges(
            10_000,
            64,
            || 0u64,
            |acc, range| {
                for i in range {
                    *acc += i as u64;
                }
            },
        );
        let total: u64 = partials.into_iter().sum();
        assert_eq!(total, (0..10_000u64).sum::<u64>());
    }
}
