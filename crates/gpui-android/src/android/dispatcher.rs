//! Android task dispatcher.
//!
//! Mirrors the two-queue model used in `gpui_linux` and `IosDispatcher`:
//!
//! * **Foreground / main-thread tasks** — posted via a pipe-backed `ALooper`
//!   callback so they run on the Android native-activity main thread (the same
//!   thread that owns the `ANativeWindow` and processes input events).
//!
//! * **Background tasks** — dispatched onto a fixed-size Rust thread-pool
//!   backed by `std::thread`.  The pool size defaults to
//!   `std::thread::available_parallelism()`.
//!
//! ## Design notes
//!
//! `ALooper` (NDK) is the native equivalent of GCD's main queue or a Linux
//! `epoll` loop.  We register a pipe file-descriptor with `ALooper_addFd` and
//! write a single byte to wake it up whenever a foreground task is enqueued.
//! The looper callback drains all pending tasks before returning.
//!
//! ## GPUI integration
//!
//! `AndroidDispatcher` implements `gpui::PlatformDispatcher` so it can be
//! used to construct `BackgroundExecutor` and `ForegroundExecutor` instances.

#![allow(unsafe_code)]

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, VecDeque},
    os::unix::io::RawFd,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{PlatformDispatcher, Priority, RunnableVariant};
use parking_lot::Mutex;

use crate::lifecycle::mark_main_thread_wake_pending;

// ── NDK / libc symbols we need ────────────────────────────────────────────────

/// `ALOOPER_POLL_CALLBACK` — the fd was signalled and the callback fired.
#[allow(dead_code)]
const ALOOPER_POLL_CALLBACK: i32 = -2;

/// `ALOOPER_EVENT_INPUT` — data is available to read on the fd.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const ALOOPER_EVENT_INPUT: i32 = 1;

#[cfg(target_os = "android")]
unsafe extern "C" {
    /// Returns the looper associated with the calling thread, or null.
    fn ALooper_forThread() -> *mut libc_looper_opaque;
    /// Adds a file-descriptor to the looper.
    fn ALooper_addFd(
        looper: *mut libc_looper_opaque,
        fd: RawFd,
        ident: i32,
        events: i32,
        callback: Option<
            unsafe extern "C" fn(fd: RawFd, events: i32, data: *mut std::ffi::c_void) -> i32,
        >,
        data: *mut std::ffi::c_void,
    ) -> i32;
    /// Removes a file-descriptor from the looper.
    fn ALooper_removeFd(looper: *mut libc_looper_opaque, fd: RawFd) -> i32;
    /// Increments the looper's reference count.
    fn ALooper_acquire(looper: *mut libc_looper_opaque);
    /// Decrements the looper's reference count.
    fn ALooper_release(looper: *mut libc_looper_opaque);
}

// Opaque C type placeholder.
#[repr(C)]
struct libc_looper_opaque {
    _priv: [u8; 0],
}

// ── task queue ────────────────────────────────────────────────────────────────

type BoxedTask = Box<dyn FnOnce() + Send + 'static>;

/// Shared state between the dispatcher and the looper callback.
struct MainQueue {
    tasks: Mutex<VecDeque<BoxedTask>>,
    /// Write end of the wake pipe.
    write_fd: RawFd,
    /// Coalesces redundant `wake_pipe` syscalls while a wake byte is already
    /// pending in the pipe before the looper drains it.
    pipe_signaled: AtomicBool,
    #[cfg(test)]
    pipe_writes: AtomicU64,
}

impl MainQueue {
    fn new(write_fd: RawFd) -> Self {
        Self {
            tasks: Mutex::new(VecDeque::new()),
            write_fd,
            pipe_signaled: AtomicBool::new(false),
            #[cfg(test)]
            pipe_writes: AtomicU64::new(0),
        }
    }

    #[inline]
    fn signal_wake_pipe(&self) {
        if !self.pipe_signaled.swap(true, Ordering::AcqRel) {
            #[cfg(test)]
            self.pipe_writes.fetch_add(1, Ordering::Relaxed);
            wake_pipe(self.write_fd);
        }
    }

    fn drain_wake_pipe(&self, read_fd: RawFd) {
        // Clear `pipe_signaled` before draining tasks so any task enqueued
        // concurrently while callbacks run will write a fresh wake byte.
        self.pipe_signaled.store(false, Ordering::Release);
        let mut buf = [0u8; 64];
        loop {
            // SAFETY: `read_fd` is a valid non-blocking pipe fd owned by `AndroidDispatcher`
            // and `buf` is a stack array valid for `buf.len()` bytes.
            let n = unsafe { libc_read(read_fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

// ── thread-pool ───────────────────────────────────────────────────────────────

/// A minimal fixed-size thread-pool for background tasks.
struct ThreadPool {
    sender: std::sync::mpsc::Sender<BoxedTask>,
}

impl ThreadPool {
    fn new(threads: usize) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<BoxedTask>();
        let receiver = Arc::new(Mutex::new(receiver));

        for i in 0..threads {
            let rx = Arc::clone(&receiver);
            std::thread::Builder::new()
                .name(format!("gpui-bg-{i}"))
                .spawn(move || {
                    loop {
                        let task = {
                            let lock = rx.lock();
                            lock.recv()
                        };
                        match task {
                            Ok(f) => f(),
                            Err(_) => break, // channel closed
                        }
                    }
                })
                .expect("failed to spawn background thread");
        }

        ThreadPool { sender }
    }

    fn dispatch(&self, task: BoxedTask) {
        // If the pool is shutting down the send will fail silently.
        let _ = self.sender.send(task);
    }
}

// ── delayed task queue ────────────────────────────────────────────────────────

struct DelayedTask {
    due: Instant,
    seq: u64,
    task: BoxedTask,
}

impl PartialEq for DelayedTask {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.seq == other.seq
    }
}

impl Eq for DelayedTask {}

impl PartialOrd for DelayedTask {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DelayedTask {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.due, self.seq).cmp(&(other.due, other.seq))
    }
}

// ── AndroidDispatcher ─────────────────────────────────────────────────────────

/// GPUI dispatcher for Android.
///
/// * Foreground tasks run on the Android main/native thread via `ALooper`.
/// * Background tasks run on a Rust thread-pool.
/// * Delayed tasks are checked on each `tick()` call (driven by the main loop).
pub struct AndroidDispatcher {
    /// Shared task queue + coalesced wake pipe for the main thread.
    main_queue: Arc<MainQueue>,
    /// Read end of the wake pipe (owned here for clean shutdown).
    read_fd: RawFd,
    /// Raw pointer to the main-thread `ALooper` (not `Send` — used only on the
    /// main thread).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    looper: *mut libc_looper_opaque,
    /// Background thread-pool.
    pool: ThreadPool,
    /// Delayed background tasks in a min-heap ordered by `(due, seq)`.
    delayed: Mutex<BinaryHeap<Reverse<DelayedTask>>>,
    /// Monotonic tie-breaker preserving FIFO order for equal `due` instants.
    next_delayed_seq: AtomicU64,
    /// Set whenever a foreground task wakes the looper. The event loop uses
    /// this after `poll_events` to schedule a GPUI frame even when the looper
    /// callback drained the task before yielding `PollEvent::Wake`.
    main_thread_wake_pending: AtomicBool,
    /// Set to `true` once `shutdown()` is called.
    shutdown: AtomicBool,
}

// SAFETY: The `looper` pointer is only ever used on the main thread
// (in `register_with_looper` and `unregister`).  The rest of the fields are
// `Send`-safe via `Mutex` / `Arc`.
unsafe impl Send for AndroidDispatcher {}
// SAFETY: All shared fields are synchronized via `Mutex`, `Arc`, and atomics;
// `looper` is only accessed on the Android main thread.
unsafe impl Sync for AndroidDispatcher {}

impl AndroidDispatcher {
    /// Create a new dispatcher.
    ///
    /// Must be called on the **main thread** so that `ALooper_forThread()`
    /// returns a valid looper.
    ///
    /// # Panics
    ///
    /// Panics if:
    /// * `pipe(2)` fails.
    /// * `ALooper_forThread()` returns null (i.e. not called on main thread).
    #[cfg(target_os = "android")]
    pub fn new() -> Arc<Self> {
        // Create wake pipe.
        let (read_fd, write_fd) = create_pipe().expect("failed to create wake pipe");

        let looper = unsafe { ALooper_forThread() };
        assert!(
            !looper.is_null(),
            "AndroidDispatcher::new() must be called on the Android main thread"
        );
        // Keep the looper alive past this thread: the dispatcher may be
        // dropped after the activity generation (and its glue thread)
        // ends, and Drop still has to unregister from the looper.
        // SAFETY: `looper` is the non-null looper of the calling thread;
        // the matching release is in `Drop`.
        unsafe { ALooper_acquire(looper) };

        let pool_threads = std::thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .max(2);

        let main_queue = Arc::new(MainQueue::new(write_fd));

        let dispatcher = Arc::new(Self {
            main_queue: Arc::clone(&main_queue),
            read_fd,
            looper,
            pool: ThreadPool::new(pool_threads),
            delayed: Mutex::new(BinaryHeap::new()),
            next_delayed_seq: AtomicU64::new(0),
            main_thread_wake_pending: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        });

        // Register the read end of the pipe with the looper so we get a
        // callback whenever a foreground task is enqueued.
        dispatcher.register_with_looper();

        log::debug!("AndroidDispatcher created (pool_threads={})", pool_threads);

        dispatcher
    }

    /// Create a dispatcher without a real `ALooper`.
    ///
    /// Safe to call from any thread (including non-Android host environments
    /// and unit tests).  Foreground tasks accumulate in the queue and must
    /// be drained manually via `flush_main_thread_tasks()`.
    pub fn new_headless() -> Arc<Self> {
        let (read_fd, write_fd) = create_pipe().expect("failed to create wake pipe");

        let pool_threads = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .max(1);

        let main_queue = Arc::new(MainQueue::new(write_fd));

        Arc::new(Self {
            main_queue,
            read_fd,
            looper: std::ptr::null_mut(), // no real looper in headless mode
            pool: ThreadPool::new(pool_threads),
            delayed: Mutex::new(BinaryHeap::new()),
            next_delayed_seq: AtomicU64::new(0),
            main_thread_wake_pending: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        })
    }

    // ── public API ────────────────────────────────────────────────────────────

    /// Returns `true` if the calling thread is the main/UI thread.
    pub fn is_main_thread(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            // On Android the main thread is the one that owns the looper we
            // registered with.  `ALooper_forThread()` returns the *same* pointer
            // if we're on that thread, or a *different* (or null) pointer otherwise.
            let current = unsafe { ALooper_forThread() };
            !current.is_null() && current == self.looper
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    /// Enqueue a task to run on the **main** (foreground) thread.
    pub fn dispatch_on_main_thread<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        if self.shutdown.load(Ordering::Relaxed) {
            return;
        }
        self.main_queue.tasks.lock().push_back(Box::new(f));
        mark_main_thread_wake_pending(&self.main_thread_wake_pending);
        self.main_queue.signal_wake_pipe();
    }

    /// Enqueue a task on the **background** thread-pool.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn dispatch<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        if self.shutdown.load(Ordering::Relaxed) {
            return;
        }
        self.pool.dispatch(Box::new(f));
    }

    /// Enqueue a task on the **background** thread-pool after `delay`.
    pub fn dispatch_after<F>(&self, delay: Duration, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.enqueue_delayed(delay, Box::new(f));
    }

    fn enqueue_delayed(&self, delay: Duration, task: BoxedTask) {
        if self.shutdown.load(Ordering::Relaxed) {
            return;
        }
        let due = Instant::now() + delay;
        let seq = self.next_delayed_seq.fetch_add(1, Ordering::Relaxed);
        let became_earliest = {
            let mut delayed = self.delayed.lock();
            let is_earliest = delayed.peek().is_none_or(|Reverse(top)| due < top.due);
            delayed.push(Reverse(DelayedTask { due, seq, task }));
            is_earliest
        };
        // Make a blocking looper recompute its timeout if this is the new
        // earliest deadline.
        if became_earliest {
            self.main_queue.signal_wake_pipe();
        }
    }

    /// Time until the earliest delayed task is due. `None` means the main
    /// looper may block until an Android event or foreground-task wake arrives.
    pub fn next_delayed_task_in(&self, now: Instant) -> Option<Duration> {
        self.delayed
            .lock()
            .peek()
            .map(|Reverse(task)| task.due.saturating_duration_since(now))
    }

    /// Returns whether a foreground task woke the looper since the last call.
    pub fn take_main_thread_wake(&self) -> bool {
        self.main_thread_wake_pending.swap(false, Ordering::AcqRel)
    }

    /// Process any delayed background tasks whose due time has passed.
    ///
    /// Should be called from the main loop on every iteration (e.g. just
    /// before calling `ALooper_pollOnce`).
    pub fn tick(&self) {
        let now = Instant::now();
        let mut ready: Vec<BoxedTask> = Vec::new();
        {
            let mut delayed = self.delayed.lock();
            while delayed.peek().is_some_and(|Reverse(d)| d.due <= now) {
                if let Some(Reverse(d)) = delayed.pop() {
                    ready.push(d.task);
                }
            }
        }
        for task in ready {
            self.pool.dispatch(task);
        }
    }

    /// Drain all pending **main-thread** tasks synchronously.
    ///
    /// Useful in tests or when the looper callback is not set up.
    pub fn flush_main_thread_tasks(&self) {
        self.main_queue.drain_wake_pipe(self.read_fd);
        loop {
            let task = self.main_queue.tasks.lock().pop_front();
            match task {
                Some(f) => f(),
                None => break,
            }
        }
    }

    /// Stop accepting new tasks and signal the thread-pool to wind down.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.unregister_from_looper();
    }

    // ── private helpers ───────────────────────────────────────────────────────

    #[cfg(target_os = "android")]
    fn register_with_looper(&self) {
        // We pass `main_queue` as the callback data pointer.  The callback
        // is a free `extern "C"` function that reconstructs the Arc from the
        // raw pointer.
        //
        // SAFETY: `self` outlives the looper registration because we hold an
        // `Arc<Self>` for the lifetime of the process (stored in
        // `GLOBAL_DISPATCHER`).
        let data_ptr = Arc::into_raw(Arc::clone(&self.main_queue)) as *mut std::ffi::c_void;

        let ret = unsafe {
            ALooper_addFd(
                self.looper,
                self.read_fd,
                0, // ident — unused when callback is Some
                ALOOPER_EVENT_INPUT,
                Some(looper_callback),
                data_ptr,
            )
        };

        if ret != 1 {
            log::warn!(
                "ALooper_addFd returned {} (expected 1); foreground dispatch may not work",
                ret
            );
        }
    }

    fn unregister_from_looper(&self) {
        #[cfg(target_os = "android")]
        {
            if self.looper.is_null() {
                return;
            }
            // SAFETY: `new` acquired a reference on this looper, so it is
            // alive until the release in `Drop`.
            unsafe {
                ALooper_removeFd(self.looper, self.read_fd);
            }
        }
    }
}

impl Default for AndroidDispatcher {
    fn default() -> Self {
        panic!(
            "AndroidDispatcher must be constructed via `AndroidDispatcher::new()` \
             on the main thread"
        );
    }
}

impl Drop for AndroidDispatcher {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.unregister_from_looper();
        #[cfg(target_os = "android")]
        if !self.looper.is_null() {
            // SAFETY: balanced with the `ALooper_acquire` in `new`.
            unsafe { ALooper_release(self.looper) };
        }
        // SAFETY: `read_fd` and `write_fd` are owned exclusively by this dispatcher
        // and closed once here in `Drop`.
        unsafe {
            libc_close(self.read_fd);
            libc_close(self.main_queue.write_fd);
        }
    }
}

// ── ALooper callback ──────────────────────────────────────────────────────────

/// Called by `ALooper` on the main thread when the wake pipe becomes readable.
///
/// Drains the entire task queue before returning 1 (keep the fd registered).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
unsafe extern "C" fn looper_callback(fd: RawFd, _events: i32, data: *mut std::ffi::c_void) -> i32 {
    // SAFETY: `data` was created by `Arc::into_raw(Arc::clone(&self.main_queue))`
    // in `register_with_looper` and is forgotten below so the Arc count stays unchanged.
    let queue_arc = unsafe { Arc::from_raw(data as *const MainQueue) };

    // Clear `pipe_signaled` and drain all pending wake bytes.
    queue_arc.drain_wake_pipe(fd);

    // Run all queued tasks.
    loop {
        let task = queue_arc.tasks.lock().pop_front();
        match task {
            Some(f) => f(),
            None => break,
        }
    }

    // Leak the Arc again so it isn't freed — the data pointer lifetime is
    // managed by `AndroidDispatcher`.
    std::mem::forget(queue_arc);

    1 // keep fd registered
}

// ── pipe helpers ──────────────────────────────────────────────────────────────

fn create_pipe() -> std::io::Result<(RawFd, RawFd)> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` points to a valid 2-element `i32` array as required by `pipe(2)`.
    let ret = unsafe { libc_pipe(fds.as_mut_ptr()) };
    if ret != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Set both ends non-blocking so we never block in the callback.
    set_nonblocking(fds[0]);
    set_nonblocking(fds[1]);
    Ok((fds[0], fds[1]))
}

fn set_nonblocking(fd: RawFd) {
    // SAFETY: `fd` is a freshly created pipe descriptor; `F_GETFL`/`F_SETFL` are safe on valid fds.
    unsafe {
        let flags = libc_fcntl(fd, LIBC_F_GETFL, 0);
        if flags >= 0 {
            libc_fcntl(fd, LIBC_F_SETFL, flags | LIBC_O_NONBLOCK);
        }
    }
}

/// Write a single wake byte to the pipe.
fn wake_pipe(write_fd: RawFd) {
    let buf = [1u8; 1];
    // SAFETY: `write_fd` is the live non-blocking write end of the dispatcher pipe and `buf` has 1 byte.
    unsafe {
        libc_write(write_fd, buf.as_ptr().cast::<std::ffi::c_void>(), 1);
    }
}

// ── minimal libc bindings ─────────────────────────────────────────────────────
// We declare only the symbols we actually use, keeping the dependency surface
// small.  The `libc` crate could be used here instead, but this avoids adding
// a workspace dependency just for this module.

const LIBC_F_GETFL: i32 = 3;
const LIBC_F_SETFL: i32 = 4;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
const LIBC_O_NONBLOCK: i32 = 0x0004;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "tvos")))]
const LIBC_O_NONBLOCK: i32 = 0o4000;

unsafe extern "C" {
    fn pipe(pipefd: *mut i32) -> i32;
    fn read(fd: i32, buf: *mut std::ffi::c_void, count: usize) -> isize;
    fn write(fd: i32, buf: *const std::ffi::c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

#[inline]
unsafe fn libc_pipe(fds: *mut i32) -> i32 {
    // SAFETY: caller guarantees `fds` points to 2 writable `i32`s.
    unsafe { pipe(fds) }
}
#[inline]
unsafe fn libc_read(fd: i32, buf: *mut std::ffi::c_void, count: usize) -> isize {
    // SAFETY: caller guarantees `fd` is open and `buf` is writable for `count` bytes.
    unsafe { read(fd, buf, count) }
}
#[inline]
unsafe fn libc_write(fd: i32, buf: *const std::ffi::c_void, count: usize) -> isize {
    // SAFETY: caller guarantees `fd` is open and `buf` is readable for `count` bytes.
    unsafe { write(fd, buf, count) }
}
#[inline]
unsafe fn libc_close(fd: i32) -> i32 {
    // SAFETY: caller guarantees `fd` is an owned open descriptor closed once.
    unsafe { close(fd) }
}
#[inline]
unsafe fn libc_fcntl(fd: i32, cmd: i32, arg: i32) -> i32 {
    // SAFETY: caller passes a valid descriptor and integer `F_GETFL`/`F_SETFL` command.
    unsafe { fcntl(fd, cmd, arg) }
}

// ── impl PlatformDispatcher ───────────────────────────────────────────────────

impl PlatformDispatcher for AndroidDispatcher {
    fn is_main_thread(&self) -> bool {
        // Delegate to the existing `is_main_thread` method.
        AndroidDispatcher::is_main_thread(self)
    }

    fn dispatch(&self, runnable: RunnableVariant, _priority: Priority) {
        // All non-realtime background tasks go to the thread-pool.
        // Priority-based scheduling is not yet implemented; all tasks are
        // treated equally by the pool.
        self.pool.dispatch(Box::new(move || {
            runnable.run();
        }));
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, _priority: Priority) {
        if self.shutdown.load(Ordering::Relaxed) {
            return;
        }
        self.main_queue.tasks.lock().push_back(Box::new(move || {
            runnable.run();
        }));
        mark_main_thread_wake_pending(&self.main_thread_wake_pending);
        self.main_queue.signal_wake_pipe();
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        self.enqueue_delayed(
            duration,
            Box::new(move || {
                runnable.run();
            }),
        );
    }

    fn spawn_realtime(&self, f: Box<dyn FnOnce() + Send>) {
        // Spawn a dedicated thread for realtime (audio) tasks, matching the
        // behaviour of the Linux dispatcher.
        std::thread::Builder::new()
            .name("gpui-realtime".to_string())
            .spawn(move || {
                f();
            })
            .expect("failed to spawn realtime thread");
    }
}

// ── tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    /// Verify that the thread-pool executes background tasks.
    #[test]
    fn background_tasks_run() {
        let pool = ThreadPool::new(2);
        let counter = Arc::new(AtomicUsize::new(0));

        for _ in 0..10 {
            let c = Arc::clone(&counter);
            pool.dispatch(Box::new(move || {
                c.fetch_add(1, Ordering::Relaxed);
            }));
        }

        // Give threads time to process.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(counter.load(Ordering::Relaxed), 10);
    }

    /// Verify that delayed tasks are not dispatched before their due time.
    #[test]
    fn delayed_tasks_not_early() {
        let dispatcher = AndroidDispatcher::new_headless();

        let ran = Arc::new(AtomicBool::new(false));
        let ran2 = Arc::clone(&ran);

        dispatcher.dispatch_after(Duration::from_secs(60), move || {
            ran2.store(true, Ordering::Relaxed);
        });

        dispatcher.tick();
        assert!(!ran.load(Ordering::Relaxed), "task should not run yet");
    }

    #[test]
    fn delayed_heap_executes_in_due_order_and_coalesces_wake_pipe() {
        let dispatcher = AndroidDispatcher::new_headless();

        // Multiple foreground enqueues before draining coalesce into 1 pipe write.
        for _ in 0..8 {
            dispatcher.dispatch_on_main_thread(|| {});
        }
        assert_eq!(dispatcher.main_queue.pipe_writes.load(Ordering::Relaxed), 1);

        // Flushing drains the pipe and resets `pipe_signaled`, allowing a fresh wake.
        dispatcher.flush_main_thread_tasks();
        dispatcher.dispatch_on_main_thread(|| {});
        assert_eq!(dispatcher.main_queue.pipe_writes.load(Ordering::Relaxed), 2);
        dispatcher.flush_main_thread_tasks();

        // Schedule delayed tasks out of order; min-heap must track the earliest due time
        // and refrain from waking the pipe when a later task is pushed after an earlier one.
        let order = Arc::new(Mutex::new(Vec::new()));
        let o1 = Arc::clone(&order);
        dispatcher.dispatch_after(Duration::from_millis(30), move || o1.lock().push(30));
        let writes_after_first = dispatcher.main_queue.pipe_writes.load(Ordering::Relaxed);
        assert_eq!(writes_after_first, 3);

        // Pushing a later deadline (60ms > 30ms) should not signal the wake pipe.
        dispatcher.flush_main_thread_tasks();
        let o2 = Arc::clone(&order);
        dispatcher.dispatch_after(Duration::from_millis(60), move || o2.lock().push(60));
        assert_eq!(
            dispatcher.main_queue.pipe_writes.load(Ordering::Relaxed),
            writes_after_first
        );

        // Pushing an earlier deadline (5ms < 30ms) becomes the new min and signals once.
        let o3 = Arc::clone(&order);
        dispatcher.dispatch_after(Duration::from_millis(5), move || o3.lock().push(5));
        assert_eq!(
            dispatcher.main_queue.pipe_writes.load(Ordering::Relaxed),
            writes_after_first + 1
        );

        std::thread::sleep(Duration::from_millis(12));
        dispatcher.tick();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(&*order.lock(), &[5]);
    }

    #[test]
    fn delayed_deadline_and_foreground_wake_are_observable() {
        let dispatcher = AndroidDispatcher::new_headless();
        assert_eq!(dispatcher.next_delayed_task_in(Instant::now()), None);
        assert!(!dispatcher.take_main_thread_wake());

        dispatcher.dispatch_after(Duration::from_secs(60), || {});
        assert!(dispatcher.next_delayed_task_in(Instant::now()).is_some());

        dispatcher.dispatch_on_main_thread(|| {});
        assert!(dispatcher.take_main_thread_wake());
        assert!(!dispatcher.take_main_thread_wake());
    }

    /// Verify pipe creation succeeds.
    #[test]
    fn pipe_creation() {
        let (r, w) = create_pipe().expect("pipe");
        // SAFETY: `r` and `w` were just created by `create_pipe` above and are closed once here.
        unsafe {
            libc_close(r);
            libc_close(w);
        }
    }
}
