use super::misc::default_showcase_path;
use super::misc::repo_root;
use gpui_python_runtime::session::{
    DEFAULT_HOST_CAPABILITIES, DEFAULT_MAX_SESSION_MESSAGE_BYTES, HostMessage, PythonMessage,
    UiEvent, parse_python_message,
};
use gpui_python_runtime::ui_ir::PythonAppIr;
use std::collections::VecDeque;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::future::Future;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, TryLockError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

type SharedResult<T> = Arc<Mutex<Option<Result<T, Box<dyn Error + Send + Sync>>>>>;

// The writer queue is small because host input messages are tiny. Its byte
// budget also bounds memory when a child stops reading its stdin pipe.
const MAX_OUTBOUND_MESSAGES: usize = 128;
const MAX_OUTBOUND_BYTES: usize = 2 * 1024 * 1024;

/// Inbound (child → host) queue bounds. The message count alone let 256
/// queued multi-MiB frames be retained; the aggregate byte budget is
/// the binding constraint. It must exceed the largest single frame
/// (16 MiB dataset/mesh frames) or a lone frame could never be queued.
const MAX_INBOUND_MESSAGES: usize = 256;
const MAX_INBOUND_BYTES: usize = 32 * 1024 * 1024;

/// Aggregate inbound byte budget shared by the reader thread (acquires
/// before queueing) and the session consumer (releases on receive).
/// Acquisition blocks the reader thread — never the GPUI thread — so a
/// chatty child back-pressures on its stdout pipe instead of growing
/// host memory.
struct InboundBudget {
    state: Mutex<InboundBudgetState>,
    freed: std::sync::Condvar,
}

struct InboundBudgetState {
    outstanding_bytes: usize,
    high_water_bytes: usize,
    max_bytes: usize,
    closed: bool,
}

impl InboundBudget {
    fn new(max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(InboundBudgetState {
                outstanding_bytes: 0,
                high_water_bytes: 0,
                max_bytes,
                closed: false,
            }),
            freed: std::sync::Condvar::new(),
        }
    }

    /// Block until `bytes` fit the budget. A single message larger than
    /// the budget is admitted when nothing else is outstanding, so a
    /// per-type-capped frame can never deadlock the reader. Returns
    /// false once the session is closed.
    fn acquire(&self, bytes: usize) -> bool {
        let mut state = self.state.lock().expect("inbound budget lock");
        loop {
            if state.closed {
                return false;
            }
            if state.outstanding_bytes == 0
                || state.outstanding_bytes.saturating_add(bytes) <= state.max_bytes
            {
                state.outstanding_bytes = state.outstanding_bytes.saturating_add(bytes);
                state.high_water_bytes = state.high_water_bytes.max(state.outstanding_bytes);
                return true;
            }
            state = self.freed.wait(state).expect("inbound budget lock");
        }
    }

    fn release(&self, bytes: usize) {
        let mut state = self.state.lock().expect("inbound budget lock");
        state.outstanding_bytes = state.outstanding_bytes.saturating_sub(bytes);
        drop(state);
        self.freed.notify_all();
    }

    fn close(&self) {
        let mut state = self.state.lock().expect("inbound budget lock");
        state.closed = true;
        drop(state);
        self.freed.notify_all();
    }

    #[cfg(test)]
    fn outstanding_bytes(&self) -> usize {
        self.state
            .lock()
            .expect("inbound budget lock")
            .outstanding_bytes
    }

    #[cfg(test)]
    fn high_water_bytes(&self) -> usize {
        self.state
            .lock()
            .expect("inbound budget lock")
            .high_water_bytes
    }
}

/// Retained-byte charge for one inbound message: control line + binary
/// payload + fixed envelope overhead.
fn inbound_charge(line_bytes: usize, payload_bytes: usize) -> usize {
    line_bytes.saturating_add(payload_bytes).saturating_add(256)
}

type InboundMessage = (usize, Result<PythonMessage, String>);

/// Acquire budget, queue `message` with its charge, and wake the
/// consumer. Returns false when the session/channel is gone.
fn send_inbound(
    tx: &SyncSender<InboundMessage>,
    budget: &InboundBudget,
    wake: &PythonSessionWake,
    charge: usize,
    message: Result<PythonMessage, String>,
) -> bool {
    if !budget.acquire(charge) {
        return false;
    }
    if let Ok(()) = tx.send((charge, message)) {
        wake.notify();
        true
    } else {
        budget.release(charge);
        false
    }
}

fn send_inbound_err(
    tx: &SyncSender<InboundMessage>,
    budget: &InboundBudget,
    wake: &PythonSessionWake,
    message: String,
) -> bool {
    let charge = inbound_charge(message.len(), 0);
    send_inbound(tx, budget, wake, charge, Err(message))
}

// Diagnostics must not retain arbitrary child output for the session lifetime.
const MAX_STDERR_LINE_BYTES: usize = 8192;
const MAX_STDERR_BYTES: usize = 256 * 1024;
const MAX_STDERR_LINES: usize = 1000;

#[derive(Default)]
struct StderrLog {
    lines: VecDeque<String>,
    bytes: usize,
}

impl StderrLog {
    fn push(&mut self, line: String) {
        if line.len() > MAX_STDERR_BYTES {
            return;
        }
        while self.lines.len() >= MAX_STDERR_LINES || self.bytes + line.len() > MAX_STDERR_BYTES {
            let Some(removed) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= removed.len();
        }
        self.bytes += line.len();
        self.lines.push_back(line);
    }
}

#[derive(Clone)]
struct PythonOutboundWriter {
    shared: Arc<OutboundWriterShared>,
}

struct OutboundWriterShared {
    state: Mutex<OutboundWriterState>,
    ready: Condvar,
    event_sequence: AtomicU64,
    overflow_requested: AtomicBool,
    close_requested: AtomicBool,
}

struct OutboundWriterState {
    queue: VecDeque<Vec<u8>>,
    outstanding_messages: usize,
    outstanding_bytes: usize,
    recovering: bool,
    recovery_pending: bool,
    close_requested: bool,
    closed: bool,
    last_error: Option<String>,
}

impl PythonOutboundWriter {
    fn new(stdin: std::process::ChildStdin) -> Self {
        Self::with_writer(stdin)
    }

    fn with_writer(writer: impl Write + Send + 'static) -> Self {
        let shared = Arc::new(OutboundWriterShared {
            state: Mutex::new(OutboundWriterState {
                queue: VecDeque::new(),
                outstanding_messages: 0,
                outstanding_bytes: 0,
                recovering: false,
                recovery_pending: false,
                close_requested: false,
                closed: false,
                last_error: None,
            }),
            ready: Condvar::new(),
            event_sequence: AtomicU64::new(0),
            overflow_requested: AtomicBool::new(false),
            close_requested: AtomicBool::new(false),
        });
        let worker_state = shared.clone();
        std::thread::Builder::new()
            .name("gpui-python-writer".into())
            .spawn(move || run_outbound_writer(writer, worker_state))
            .expect("failed to start Python session writer");
        Self { shared }
    }

    fn send(&self, message: &HostMessage) -> Result<(), Box<dyn Error + Send + Sync>> {
        if matches!(message, HostMessage::Event(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sequenced host events must use the ordered event dispatcher",
            )
            .into());
        }
        let mut bytes = serde_json::to_vec(message)?;
        if bytes.len() > DEFAULT_MAX_SESSION_MESSAGE_BYTES {
            return Err("host session message exceeds maximum size".into());
        }
        bytes.push(b'\n');
        let mut state = match self.shared.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Python host-to-child queue is busy",
                )
                .into());
            }
            Err(TryLockError::Poisoned(_)) => {
                return Err("python writer queue lock poisoned".into());
            }
        };
        apply_requested_close(&self.shared, &mut state);
        apply_requested_overflow(&self.shared, &mut state);
        if state.closed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                state
                    .last_error
                    .as_deref()
                    .unwrap_or("Python writer is closed"),
            )
            .into());
        }
        if state.close_requested {
            return Err(
                io::Error::new(io::ErrorKind::BrokenPipe, "Python writer is closing").into(),
            );
        }
        if state.recovery_pending || state.recovering {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Python event stream is recovering after overflow",
            )
            .into());
        }
        let over_limit = state.outstanding_messages >= MAX_OUTBOUND_MESSAGES
            || state.outstanding_bytes.saturating_add(bytes.len()) > MAX_OUTBOUND_BYTES;
        if over_limit {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Python host-to-child queue is full",
            )
            .into());
        }
        state.outstanding_messages += 1;
        state.outstanding_bytes += bytes.len();
        state.queue.push_back(bytes);
        self.shared.ready.notify_one();
        Ok(())
    }

    fn dispatch(
        &self,
        node_id: String,
        event: String,
        action: Option<String>,
        payload: serde_json::Value,
    ) -> Result<String, Box<dyn Error + Send + Sync>> {
        let message = HostMessage::Event(UiEvent {
            id: "event-00000000000000000000".into(),
            node_id,
            event,
            action,
            payload,
            sequence: u64::MAX,
        });
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(b'\n');

        let mut state = match self.shared.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => {
                request_overflow_recovery(&self.shared);
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Python event queue is busy; cancellation recovery scheduled",
                )
                .into());
            }
            Err(TryLockError::Poisoned(_)) => {
                return Err("python writer queue lock poisoned".into());
            }
        };
        apply_requested_close(&self.shared, &mut state);
        apply_requested_overflow(&self.shared, &mut state);
        if state.closed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                state
                    .last_error
                    .as_deref()
                    .unwrap_or("Python writer is closed"),
            )
            .into());
        }
        if state.close_requested {
            return Err(
                io::Error::new(io::ErrorKind::BrokenPipe, "Python writer is closing").into(),
            );
        }
        if state.recovery_pending || state.recovering {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Python event stream is recovering after overflow",
            )
            .into());
        }
        let sequence = self
            .shared
            .event_sequence
            .load(Ordering::Relaxed)
            .checked_add(1)
            .ok_or("Python event sequence exhausted")?;
        let sequence_text = sequence.to_string();
        let sequence_digits = sequence_text.as_bytes();
        let actual_size = bytes
            .len()
            .saturating_sub(u64::MAX.to_string().len())
            .saturating_add(sequence_digits.len());
        if actual_size > DEFAULT_MAX_SESSION_MESSAGE_BYTES {
            return Err("host session message exceeds maximum size".into());
        }
        let over_limit = state.outstanding_messages >= MAX_OUTBOUND_MESSAGES
            || state.outstanding_bytes.saturating_add(actual_size) > MAX_OUTBOUND_BYTES;
        if over_limit {
            state.recovery_pending = true;
            self.shared.ready.notify_one();
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Python event queue overflow; cancellation recovery scheduled",
            )
            .into());
        }
        patch_event_identity(&mut bytes, sequence, sequence_digits)?;
        self.shared
            .event_sequence
            .store(sequence, Ordering::Relaxed);
        state.outstanding_messages += 1;
        state.outstanding_bytes += bytes.len();
        state.queue.push_back(bytes);
        self.shared.ready.notify_one();
        Ok(format!("event-{sequence:020}"))
    }

    fn close(&self) {
        self.shared.close_requested.store(true, Ordering::Release);
        if let Ok(mut state) = self.shared.state.try_lock() {
            state.close_requested = true;
        }
        self.shared.ready.notify_one();
    }

    fn close_and_wait(&self, timeout: Duration) {
        self.close();
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        let deadline = Instant::now() + timeout;
        while !state.closed {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            state = match self.shared.ready.wait_timeout(state, remaining) {
                Ok((state, _)) => state,
                Err(_) => break,
            };
        }
    }
}

fn request_overflow_recovery(shared: &OutboundWriterShared) {
    if shared.close_requested.load(Ordering::Acquire) {
        return;
    }
    shared.overflow_requested.store(true, Ordering::Release);
    shared.ready.notify_one();
}

fn apply_requested_close(shared: &OutboundWriterShared, state: &mut OutboundWriterState) {
    if shared.close_requested.swap(false, Ordering::AcqRel) {
        state.close_requested = true;
        shared.ready.notify_one();
    }
}

fn apply_requested_overflow(shared: &OutboundWriterShared, state: &mut OutboundWriterState) {
    if shared.overflow_requested.swap(false, Ordering::AcqRel)
        && !state.closed
        && !state.close_requested
    {
        state.recovery_pending = true;
        shared.ready.notify_one();
    }
}

fn patch_event_identity(
    bytes: &mut Vec<u8>,
    sequence: u64,
    sequence_digits: &[u8],
) -> io::Result<()> {
    const ID_PLACEHOLDER: &[u8] = b"event-00000000000000000000";
    const SEQUENCE_PLACEHOLDER: &[u8] = b"18446744073709551615";
    const SEQUENCE_SUFFIX_LEN: usize = SEQUENCE_PLACEHOLDER.len() + 2;

    let id_start = bytes
        .windows(ID_PLACEHOLDER.len())
        .position(|window| window == ID_PLACEHOLDER)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "event id placeholder missing")
        })?;
    let id_digits = format!("{sequence:020}");
    bytes[id_start + b"event-".len()..id_start + ID_PLACEHOLDER.len()]
        .copy_from_slice(id_digits.as_bytes());

    let sequence_start = bytes
        .len()
        .checked_sub(SEQUENCE_SUFFIX_LEN)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "event sequence placeholder missing",
            )
        })?;
    if &bytes[sequence_start..sequence_start + SEQUENCE_PLACEHOLDER.len()] != SEQUENCE_PLACEHOLDER
        || &bytes[sequence_start + SEQUENCE_PLACEHOLDER.len()..] != b"}\n"
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "event sequence must be the final serialized field",
        ));
    }
    bytes.splice(
        sequence_start..sequence_start + SEQUENCE_PLACEHOLDER.len(),
        sequence_digits.iter().copied(),
    );
    Ok(())
}

const OUTBOUND_IDLE_POLL_INITIAL: Duration = Duration::from_millis(10);
const OUTBOUND_IDLE_POLL_MAX: Duration = Duration::from_millis(250);

fn next_idle_poll_interval(current: Duration) -> Duration {
    current
        .saturating_mul(2)
        .clamp(OUTBOUND_IDLE_POLL_INITIAL, OUTBOUND_IDLE_POLL_MAX)
}

fn run_outbound_writer(mut writer: impl Write, shared: Arc<OutboundWriterShared>) {
    let mut idle_wait = OUTBOUND_IDLE_POLL_INITIAL;
    loop {
        let next = {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            loop {
                apply_requested_close(&shared, &mut state);
                apply_requested_overflow(&shared, &mut state);
                if let Some(bytes) = state.queue.pop_front() {
                    idle_wait = OUTBOUND_IDLE_POLL_INITIAL;
                    break Some(bytes);
                }
                if state.recovery_pending && !state.recovering {
                    state.recovery_pending = false;
                    state.recovering = true;
                    idle_wait = OUTBOUND_IDLE_POLL_INITIAL;
                    break None;
                }
                if state.close_requested {
                    let _ = writer.flush();
                    state.closed = true;
                    shared.ready.notify_all();
                    return;
                }
                state = match shared.ready.wait_timeout(state, idle_wait) {
                    Ok((state, wait_result)) => {
                        idle_wait = if wait_result.timed_out() {
                            next_idle_poll_interval(idle_wait)
                        } else {
                            OUTBOUND_IDLE_POLL_INITIAL
                        };
                        state
                    }
                    Err(_) => return,
                };
            }
        };

        let (bytes, is_recovery) = if let Some(bytes) = next {
            (bytes, false)
        } else {
            let sequence = shared.event_sequence.fetch_add(1, Ordering::Relaxed) + 1;
            let recovery = HostMessage::Event(UiEvent {
                id: format!("event-{sequence:020}"),
                sequence,
                node_id: "__host__".into(),
                event: "scene2d.cancel_all".into(),
                action: Some("scene2d_cancel_all".into()),
                payload: serde_json::json!({
                    "type": "scene2d.cancel_all",
                    "reason": "outbound_overflow",
                }),
            });
            let mut bytes = match serde_json::to_vec(&recovery) {
                Ok(bytes) => bytes,
                Err(error) => {
                    fail_outbound_writer(&shared, error.to_string());
                    return;
                }
            };
            bytes.push(b'\n');
            (bytes, true)
        };

        let result = writer.write_all(&bytes).and_then(|()| writer.flush());
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        match result {
            Ok(()) if is_recovery => {
                state.recovering = false;
            }
            Ok(()) => {
                state.outstanding_messages = state.outstanding_messages.saturating_sub(1);
                state.outstanding_bytes = state.outstanding_bytes.saturating_sub(bytes.len());
            }
            Err(error) => {
                state.last_error = Some(error.to_string());
                state.closed = true;
                state.queue.clear();
                state.outstanding_messages = 0;
                state.outstanding_bytes = 0;
                shared.ready.notify_all();
                return;
            }
        }
        shared.ready.notify_all();
    }
}

fn fail_outbound_writer(shared: &OutboundWriterShared, error: String) {
    if let Ok(mut state) = shared.state.lock() {
        state.last_error = Some(error);
        state.closed = true;
        state.queue.clear();
        state.outstanding_messages = 0;
        state.outstanding_bytes = 0;
        shared.ready.notify_all();
    }
}

#[derive(Clone)]
struct MmapSessionConfig {
    directory: PathBuf,
    token: String,
}

/// Who must be waited on when the session ends: a desktop child process
/// (which can be killed after the shutdown deadline) or the in-process
/// interpreter thread of an embedded session (which cannot be killed and
/// is left detached if it ignores both `shutdown` and pipe close).
enum SessionSupervision {
    Child(std::process::Child),
    InProcess,
    ServeStdio,
    #[cfg(all(
        feature = "embedded",
        any(test, target_os = "ios", target_os = "tvos", target_os = "android")
    ))]
    Embedded(gpui_python_runtime::embedded::EmbeddedThread),
}

impl SessionSupervision {
    /// Waits up to `timeout` for the interpreter to exit.
    ///
    /// Returns whether exit was observed. A child process that misses the
    /// deadline is killed; an embedded thread is simply left running.
    fn wait_exited(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        match self {
            Self::InProcess | Self::ServeStdio => true,
            Self::Child(child) => loop {
                match child.try_wait() {
                    Ok(Some(_)) => return true,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok(None) | Err(_) => {
                        let _ = child.kill();
                        return child.wait().is_ok() || child.try_wait().ok().flatten().is_some();
                    }
                }
            },
            #[cfg(all(
                feature = "embedded",
                any(test, target_os = "ios", target_os = "tvos", target_os = "android")
            ))]
            Self::Embedded(thread) => loop {
                if thread.try_join().is_some() {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            },
        }
    }
}

/// Supervised persistent Python session. Stdout and stderr are drained on
/// helper threads, so neither a chatty application nor a stalled GPUI frame
/// can block the interpreter on a full pipe.
pub struct PythonSession {
    supervision: Arc<Mutex<SessionSupervision>>,
    outbound: PythonOutboundWriter,
    messages: Receiver<InboundMessage>,
    inbound: Arc<InboundBudget>,
    /// Messages emitted by `on_session_ready` can legally precede the initial
    /// snapshot (for example restored job updates). Keep them until the host
    /// entity has been constructed instead of treating ordering as fatal.
    /// Charges stay attached so the aggregate budget covers this queue too.
    pending: Arc<Mutex<VecDeque<InboundMessage>>>,
    stderr: Arc<Mutex<StderrLog>>,
    wake: PythonSessionWake,
    /// Owns and crash-cleans all mmap publication files for this session.
    resource_directory: Arc<Mutex<Option<tempfile::TempDir>>>,
    mmap_config: Option<MmapSessionConfig>,
}

/// A zero-allocation bridge from the blocking stdout reader to GPUI's async
/// executor. A notification coalesces messages; the entity drains the actual
/// bounded channel on the foreground task.
#[derive(Clone)]
pub struct PythonSessionWake {
    notified: Arc<std::sync::atomic::AtomicBool>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl PythonSessionWake {
    fn new() -> Self {
        Self {
            notified: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            waker: Arc::new(Mutex::new(None)),
        }
    }

    fn notify(&self) {
        self.notified.store(true, Ordering::Release);
        if let Some(waker) = self.waker.lock().ok().and_then(|mut waker| waker.take()) {
            waker.wake();
        }
    }
}

impl Future for PythonSessionWake {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.notified.swap(false, Ordering::AcqRel) {
            return Poll::Ready(());
        }
        if let Ok(mut waker) = self.waker.lock() {
            *waker = Some(cx.waker().clone());
        }
        if self.notified.swap(false, Ordering::AcqRel) {
            if let Ok(mut waker) = self.waker.lock() {
                *waker = None;
            }
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// Cloneable, write-only half of a session for native UI callbacks. The
/// receiver remains owned by `PythonSession`, while controls can emit events
/// from their `'static` callback closures.
#[derive(Clone)]
pub struct PythonEventSink {
    outbound: PythonOutboundWriter,
}

/// Handle used by an in-process embedding host (such as `rele-gpui`'s Elisp runtime)
/// to push snapshots, patches, Arrow datasets, and 3D mesh frames into [`PythonIrShowcase`].
#[derive(Clone)]
pub struct InProcessHostHandle {
    tx: SyncSender<InboundMessage>,
    inbound: Arc<InboundBudget>,
    wake: PythonSessionWake,
}

/// Computes an inbound byte-budget charge for an in-process message from its
/// serialized control JSON plus any `#[serde(skip)]` binary payload bytes.
fn in_process_message_charge(message: &PythonMessage) -> usize {
    let payload_bytes = match message {
        PythonMessage::ResourceFrame(frame) => frame.payload.len(),
        PythonMessage::DatasetFrame(frame) => frame.payload.len(),
        PythonMessage::MappedDatasetFrame(frame) => frame
            .payload
            .as_ref()
            .map_or(frame.byte_length, |payload| payload.len()),
        PythonMessage::MeshFrame(frame) => frame.payload.len(),
        _ => 0,
    };
    let serialized_bytes = serde_json::to_vec(message).map_or(0, |bytes| bytes.len());
    inbound_charge(serialized_bytes, payload_bytes)
}

impl InProcessHostHandle {
    /// Queues `message` for the attached [`PythonIrShowcase`] and wakes GPUI's foreground task.
    pub fn send(&self, message: PythonMessage) -> Result<(), String> {
        let charge = in_process_message_charge(&message);
        if send_inbound(&self.tx, &self.inbound, &self.wake, charge, Ok(message)) {
            Ok(())
        } else {
            Err("in-process host session is closed".into())
        }
    }
}

struct InProcessCallbackWriter<F> {
    buffer: Vec<u8>,
    callback: F,
}

impl<F: Fn(HostMessage) + Send + 'static> Write for InProcessCallbackWriter<F> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(buf);
        while let Some(newline_pos) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=newline_pos).collect();
            if let Ok(msg) = serde_json::from_slice::<HostMessage>(&line) {
                (self.callback)(msg);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Creates a lightweight in-process [`PythonSession`] and [`InProcessHostHandle`] pair
/// without spawning any external Python child process.
pub fn new_in_process_session(
    on_host_message: impl Fn(HostMessage) + Send + Sync + 'static,
) -> (PythonSession, InProcessHostHandle) {
    let (tx, rx) = mpsc::sync_channel(MAX_INBOUND_MESSAGES);
    let inbound = Arc::new(InboundBudget::new(MAX_INBOUND_BYTES));
    let wake = PythonSessionWake::new();
    let outbound = PythonOutboundWriter::with_writer(InProcessCallbackWriter {
        buffer: Vec::with_capacity(1024),
        callback: on_host_message,
    });
    let handle = InProcessHostHandle {
        tx,
        inbound: inbound.clone(),
        wake: wake.clone(),
    };
    let session = PythonSession {
        supervision: Arc::new(Mutex::new(SessionSupervision::InProcess)),
        outbound,
        messages: rx,
        inbound,
        pending: Arc::new(Mutex::new(VecDeque::new())),
        stderr: Arc::new(Mutex::new(StderrLog::default())),
        wake,
        resource_directory: Arc::new(Mutex::new(None)),
        mmap_config: None,
    };
    (session, handle)
}

/// Synchronous cleanup guard for `--gpui-serve` sessions so `HostMessage::Shutdown`
/// is flushed to stdout and the private `TempDir` is removed before `main_host()` returns.
#[cfg(feature = "showcase")]
pub(crate) struct ServeCleanupHandle {
    outbound: PythonOutboundWriter,
    inbound: Arc<InboundBudget>,
    resource_directory: Arc<Mutex<Option<tempfile::TempDir>>>,
}

#[cfg(feature = "showcase")]
impl ServeCleanupHandle {
    pub(crate) fn finish_sync(&self) {
        self.inbound.close();
        send_shutdown_when_available(&self.outbound);
        self.outbound.close_and_wait(shutdown_timeout());
        cleanup_resource_directory(&self.resource_directory);
    }
}

impl PythonEventSink {
    pub fn send(&self, message: &HostMessage) -> Result<(), Box<dyn Error + Send + Sync>> {
        self.outbound.send(message)
    }

    pub fn dispatch(
        &self,
        node_id: impl Into<String>,
        event: impl Into<String>,
        action: Option<String>,
        payload: serde_json::Value,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        self.outbound
            .dispatch(node_id.into(), event.into(), action, payload)
            .map(|_| ())
    }

    pub fn dispatch_with_id(
        &self,
        node_id: impl Into<String>,
        event: impl Into<String>,
        action: Option<String>,
        payload: serde_json::Value,
    ) -> Result<String, Box<dyn Error + Send + Sync>> {
        self.outbound
            .dispatch(node_id.into(), event.into(), action, payload)
    }

    #[cfg(test)]
    pub fn close(&self) {
        self.outbound.close();
    }
}

#[cfg(test)]
pub(super) fn test_event_sink(writer: impl Write + Send + 'static) -> PythonEventSink {
    PythonEventSink {
        outbound: PythonOutboundWriter::with_writer(writer),
    }
}

impl PythonSession {
    pub fn wake_handle(&self) -> PythonSessionWake {
        self.wake.clone()
    }

    /// Re-notifies the UI executor when a bounded frame budget leaves work in
    /// the inbound queue.
    pub fn reschedule_drain(&self) {
        self.wake.notify();
    }

    pub fn event_sink(&self) -> PythonEventSink {
        PythonEventSink {
            outbound: self.outbound.clone(),
        }
    }

    pub fn send(&self, message: &HostMessage) -> Result<(), Box<dyn Error + Send + Sync>> {
        self.outbound.send(message)
    }

    pub fn try_recv(&self) -> Option<Result<PythonMessage, String>> {
        if let Ok(mut pending) = self.pending.lock()
            && let Some((charge, message)) = pending.pop_front()
        {
            self.inbound.release(charge);
            return Some(message);
        }
        self.messages.try_recv().ok().map(|(charge, message)| {
            self.inbound.release(charge);
            message
        })
    }

    pub fn stderr_diagnostics(&self) -> String {
        self.stderr
            .lock()
            .map_or_default(|log| log.lines.iter().rev().take(30).cloned().collect::<Vec<_>>())
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[cfg(test)]
    fn recv(&self) -> Result<PythonMessage, Box<dyn Error + Send + Sync>> {
        let (charge, message) = self.recv_charged()?;
        self.inbound.release(charge);
        message.map_err(Into::into)
    }

    /// Receive with the inbound charge still attached (startup replay
    /// keeps charges so `pending` stays inside the aggregate budget).
    fn recv_charged(&self) -> Result<InboundMessage, Box<dyn Error + Send + Sync>> {
        if let Ok(mut pending) = self.pending.lock()
            && let Some(message) = pending.pop_front()
        {
            return Ok(message);
        }
        self.messages
            .recv()
            .map_err(|error| -> Box<dyn Error + Send + Sync> { error.to_string().into() })
    }

    fn prepend_messages(&self, messages: Vec<InboundMessage>) {
        if let Ok(mut pending) = self.pending.lock() {
            for message in messages.into_iter().rev() {
                pending.push_front(message);
            }
        }
    }

    pub fn is_serve_stdio(&self) -> bool {
        self.supervision
            .lock()
            .is_ok_and(|guard| matches!(*guard, SessionSupervision::ServeStdio))
    }

    #[cfg(feature = "showcase")]
    pub(crate) fn serve_cleanup_handle(&self) -> ServeCleanupHandle {
        ServeCleanupHandle {
            outbound: self.outbound.clone(),
            inbound: self.inbound.clone(),
            resource_directory: self.resource_directory.clone(),
        }
    }

    #[cfg(test)]
    pub fn shutdown(&self) {
        self.wake.notify();
        send_shutdown_when_available(&self.outbound);
        let exited = self
            .supervision
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .wait_exited(shutdown_timeout());
        if self.is_serve_stdio() {
            self.outbound.close_and_wait(shutdown_timeout());
        } else {
            self.outbound.close();
        }
        if exited {
            cleanup_resource_directory(&self.resource_directory);
        }
    }
}

impl Drop for PythonSession {
    fn drop(&mut self) {
        self.wake.notify();
        // Unblock a reader thread waiting on the inbound byte budget.
        self.inbound.close();
        if self.is_serve_stdio() {
            send_shutdown_when_available(&self.outbound);
            self.outbound.close_and_wait(shutdown_timeout());
            cleanup_resource_directory(&self.resource_directory);
            return;
        }
        let supervision = self.supervision.clone();
        let outbound = self.outbound.clone();
        let resource_directory = self.resource_directory.clone();
        let timeout = shutdown_timeout();
        let _ = std::thread::Builder::new()
            .name("gpui-python-reaper".into())
            .spawn(move || {
                send_shutdown_when_available(&outbound);
                outbound.close();
                if let Ok(mut supervision) = supervision.lock() {
                    let _ = supervision.wait_exited(timeout);
                }
                outbound.close();
                cleanup_resource_directory(&resource_directory);
            });
    }
}

fn cleanup_resource_directory(resource_directory: &Mutex<Option<tempfile::TempDir>>) {
    let mut resource_directory = resource_directory
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    drop(resource_directory.take());
}

fn shutdown_timeout() -> Duration {
    env::var("GPUI_TOOLKIT_SHUTDOWN_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(Duration::from_secs(2), Duration::from_millis)
}

fn send_shutdown_when_available(outbound: &PythonOutboundWriter) {
    let message = HostMessage::Shutdown(gpui_python_runtime::session::Shutdown {
        reason: "host_shutdown".into(),
    });
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match outbound.send(&message) {
            Ok(()) => break,
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::WouldBlock)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => break,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HostCliTarget {
    ServeStdio,
    Script {
        path: PathBuf,
        args: Vec<OsString>,
    },
}

pub(crate) fn parse_host_cli_args(
    args: impl IntoIterator<Item = OsString>,
) -> Result<HostCliTarget, String> {
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return Err(
            "missing Python script path (usage: gpui-python-host <script.py> [args...] | --gpui-serve)"
                .into(),
        );
    };
    if first == "--gpui-serve" {
        if iter.next().is_some() {
            return Err("unexpected arguments after --gpui-serve".into());
        }
        return Ok(HostCliTarget::ServeStdio);
    }
    let mut rest: Vec<OsString> = iter.collect();
    if rest.first().is_some_and(|arg| arg == "--") {
        rest.remove(0);
    }
    Ok(HostCliTarget::Script {
        path: PathBuf::from(first),
        args: rest,
    })
}

pub(crate) fn parse_showcase_cli_args(args: impl IntoIterator<Item = OsString>) -> HostCliTarget {
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return HostCliTarget::Script {
            path: default_showcase_path(),
            args: Vec::new(),
        };
    };
    let mut rest: Vec<OsString> = iter.collect();
    if first == "--gpui-serve" && rest.is_empty() {
        return HostCliTarget::ServeStdio;
    }
    if rest.first().is_some_and(|arg| arg == "--") {
        rest.remove(0);
    }
    HostCliTarget::Script {
        path: PathBuf::from(first),
        args: rest,
    }
}

fn create_session_resource_directory()
-> Result<(tempfile::TempDir, MmapSessionConfig), Box<dyn Error + Send + Sync>> {
    let resource_directory = tempfile::Builder::new()
        .prefix("gpui-toolkit-resource-")
        .rand_bytes(32)
        .tempdir()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            resource_directory.path(),
            std::fs::Permissions::from_mode(0o700),
        )?;
    };
    let resource_token = resource_directory
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("resource directory name is not UTF-8")?
        .to_owned();
    let mmap_config = MmapSessionConfig {
        directory: resource_directory.path().to_path_buf(),
        token: resource_token,
    };
    Ok((resource_directory, mmap_config))
}

#[cfg(feature = "showcase")]
pub(crate) fn spawn_serve_stdio_session() -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    spawn_serve_stdio_session_with_io(BufReader::new(io::stdin()), io::stdout())
}

fn spawn_serve_stdio_session_with_io<R: BufRead + Send + 'static, W: Write + Send + 'static>(
    reader: R,
    writer: W,
) -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    let (resource_directory, mmap_config) = create_session_resource_directory()?;
    let outbound = PythonOutboundWriter::with_writer(writer);
    Ok(assemble_python_session(
        reader,
        outbound,
        SessionSupervision::ServeStdio,
        Some(mmap_config),
        Some(resource_directory),
        Arc::new(Mutex::new(StderrLog::default())),
    ))
}

pub(super) fn spawn_python_session() -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    match parse_showcase_cli_args(env::args_os().skip(1)) {
        HostCliTarget::ServeStdio => spawn_serve_stdio_session_with_io(
            BufReader::new(io::stdin()),
            io::stdout(),
        ),
        HostCliTarget::Script { path, args } => {
            spawn_python_session_with_args(path, &args, false)
        }
    }
}

#[cfg(test)]
fn spawn_python_session_for_script(
    script: PathBuf,
) -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    spawn_python_session_with_args(script, &[], false)
}

pub(super) fn spawn_python_session_with_args(
    script: PathBuf,
    script_args: &[OsString],
    standalone_host: bool,
) -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    let (resource_directory, mmap_config) = create_session_resource_directory()?;
    let mut child = Command::new(python_executable())
        .arg(&script)
        .args(script_args)
        .env("GPUI_TOOLKIT_SESSION", "1")
        .env("PYTHONPATH", python_path_for_mode(&script, standalone_host))
        .env("GPUI_TOOLKIT_RESOURCE_DIR", resource_directory.path())
        .env("GPUI_TOOLKIT_RESOURCE_TOKEN", &mmap_config.token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take().ok_or("failed to capture Python stdin")?;
    let outbound = PythonOutboundWriter::new(stdin);
    let stdout = child
        .stdout
        .take()
        .ok_or("failed to capture Python stdout")?;
    let stderr = child
        .stderr
        .take()
        .ok_or("failed to capture Python stderr")?;
    let stderr_lines = Arc::new(Mutex::new(StderrLog::default()));
    let stderr_sink = stderr_lines.clone();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            let diagnostic = match read_control_line(&mut reader, &mut line, MAX_STDERR_LINE_BYTES)
            {
                Ok(ControlLine::End) | Err(_) => break,
                Ok(ControlLine::Message) => String::from_utf8_lossy(&line)
                    .trim_end_matches(['\r', '\n'])
                    .to_string(),
                Ok(ControlLine::Oversized) => "[oversized Python stderr line omitted]".into(),
            };
            stderr_sink.lock().expect("stderr lock").push(diagnostic);
        }
    });
    Ok(assemble_python_session(
        BufReader::new(stdout),
        outbound,
        SessionSupervision::Child(child),
        Some(mmap_config),
        Some(resource_directory),
        stderr_lines,
    ))
}

/// Builds the supervised session around one transport: a desktop child's
/// stdio pipes or the OS pipes of an embedded interpreter thread. Both
/// feed the same bounded reader, outbound writer queue, and wire parser.
fn assemble_python_session<R: BufRead + Send + 'static>(
    stdout: R,
    outbound: PythonOutboundWriter,
    supervision: SessionSupervision,
    mmap_config: Option<MmapSessionConfig>,
    resource_directory: Option<tempfile::TempDir>,
    stderr_lines: Arc<Mutex<StderrLog>>,
) -> PythonSession {
    // Keep the render thread decoupled from a chatty interpreter while
    // bounding host memory. Backpressure is applied on this reader thread,
    // never in GPUI.
    let (tx, rx) = mpsc::sync_channel(MAX_INBOUND_MESSAGES);
    let inbound = Arc::new(InboundBudget::new(MAX_INBOUND_BYTES));
    let reader_budget = inbound.clone();
    let wake = PythonSessionWake::new();
    let reader_wake = wake.clone();
    let reader_mmap = mmap_config.clone();
    std::thread::spawn(move || {
        read_python_messages_with_mmap(stdout, tx, reader_budget, reader_wake, reader_mmap);
    });
    PythonSession {
        supervision: Arc::new(Mutex::new(supervision)),
        outbound,
        messages: rx,
        inbound,
        pending: Arc::new(Mutex::new(VecDeque::new())),
        stderr: stderr_lines,
        wake,
        resource_directory: Arc::new(Mutex::new(resource_directory)),
        mmap_config,
    }
}

/// Host capabilities for an embedded session: everything the desktop host
/// advertises except mmap resource files, which need a shared filesystem
/// directory. Datasets and arrays fall back to bounded binary pipe frames.
#[cfg(all(
    feature = "embedded",
    any(test, target_os = "ios", target_os = "tvos", target_os = "android")
))]
fn embedded_capabilities() -> Vec<String> {
    DEFAULT_HOST_CAPABILITIES
        .iter()
        .filter(|capability| **capability != "resource_mmap_frames")
        .map(|capability| (*capability).into())
        .collect()
}

/// Starts the app in the embedded interpreter (mobile hosts) and wraps its
/// pipes in the same supervised session as the desktop child process.
#[cfg(all(
    feature = "embedded",
    any(test, target_os = "ios", target_os = "tvos", target_os = "android")
))]
pub(super) fn spawn_embedded_python_session(
    script: PathBuf,
    python_paths: Vec<PathBuf>,
) -> Result<PythonSession, Box<dyn Error + Send + Sync>> {
    let embedded = gpui_python_runtime::embedded::spawn_embedded_session(&script, &python_paths)?;
    let (reader, writer, thread) = embedded.into_transport();
    Ok(assemble_python_session(
        reader,
        PythonOutboundWriter::with_writer(writer),
        SessionSupervision::Embedded(thread),
        None,
        None,
        Arc::new(Mutex::new(StderrLog::default())),
    ))
}

#[cfg(test)]
fn read_python_messages<R: BufRead>(
    reader: R,
    tx: SyncSender<InboundMessage>,
    reader_wake: PythonSessionWake,
) {
    read_python_messages_with_mmap(
        reader,
        tx,
        Arc::new(InboundBudget::new(MAX_INBOUND_BYTES)),
        reader_wake,
        None,
    );
}

fn prepare_mapped_frame(
    frame: &mut gpui_python_runtime::dataset_frames::MappedDatasetFrame,
    config: Option<&MmapSessionConfig>,
) -> Result<(), String> {
    let config = config.ok_or_else(|| {
        "Python requested mmap transport outside a negotiated session".to_string()
    })?;
    if frame.session_token != config.token {
        return Err("Python mmap session token does not match".into());
    }
    frame
        .validate_header()
        .map_err(|error| format!("invalid Python mmap frame header: {error}"))?;
    let relative = Path::new(&frame.filename);
    let mut components = relative.components();
    if !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
    {
        return Err("Python mmap frame filename is not local".into());
    }
    let path = config.directory.join(relative);
    let payload = gpui_python_runtime::dataset_frames::MappedDatasetPayload::map_file(
        &path,
        frame.byte_length,
    )
    .map_err(|error| {
        let _ = std::fs::remove_file(&path);
        format!("invalid Python mmap frame: {error}")
    })?;
    frame.payload = Some(Arc::new(payload));
    frame
        .validate()
        .map_err(|error| format!("invalid Python mmap frame: {error}"))
}

#[derive(Debug, PartialEq, Eq)]
enum ControlLine {
    End,
    Message,
    Oversized,
}

fn read_control_line<R: BufRead>(
    reader: &mut R,
    line: &mut Vec<u8>,
    limit: usize,
) -> io::Result<ControlLine> {
    line.clear();
    // Permit CRLF while keeping the payload limit independent of delimiters.
    let wire_limit = limit.saturating_add(2);
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if oversized {
                ControlLine::Oversized
            } else if line.is_empty() {
                ControlLine::End
            } else {
                ControlLine::Message
            });
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let consumed = newline.map_or(available.len(), |index| index + 1);
        if !oversized {
            if consumed > wire_limit.saturating_sub(line.len()) {
                oversized = true;
                line.clear();
                // An oversized line cannot permanently retain a giant buffer.
                line.shrink_to(64 * 1024);
            } else {
                line.try_reserve(consumed)
                    .map_err(|_| io::Error::other("cannot allocate Python control line"))?;
                line.extend_from_slice(&available[..consumed]);
            }
        }
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(if oversized {
                ControlLine::Oversized
            } else {
                ControlLine::Message
            });
        }
    }
}

fn read_python_messages_with_mmap<R: BufRead>(
    mut reader: R,
    tx: SyncSender<InboundMessage>,
    budget: Arc<InboundBudget>,
    reader_wake: PythonSessionWake,
    mmap_config: Option<MmapSessionConfig>,
) {
    let mut line = Vec::new();
    loop {
        match read_control_line(&mut reader, &mut line, DEFAULT_MAX_SESSION_MESSAGE_BYTES) {
            Ok(ControlLine::End) => {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python process closed its session stream".into(),
                );
                return;
            }
            Ok(ControlLine::Message) => {}
            Ok(ControlLine::Oversized) => {
                if !send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python session message exceeds maximum size".into(),
                ) {
                    return;
                }
                continue;
            }
            Err(error) => {
                send_inbound_err(&tx, &budget, &reader_wake, error.to_string());
                return;
            }
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        if line.len() > DEFAULT_MAX_SESSION_MESSAGE_BYTES {
            send_inbound_err(
                &tx,
                &budget,
                &reader_wake,
                "Python session message exceeds maximum size".into(),
            );
            // The bounded reader consumed the complete control line, so the
            // newline-delimited stream is still synchronized. Keep the
            // child alive and allow a later valid patch or heartbeat to
            // recover the session.
            continue;
        }
        let mut parsed = match parse_python_message(&line, DEFAULT_MAX_SESSION_MESSAGE_BYTES) {
            Ok(message) => message,
            Err(error) => {
                send_inbound_err(&tx, &budget, &reader_wake, error.to_string());
                // JSON/control-message failures are line-local. The
                // reader has consumed the delimiter, unlike a malformed
                // binary frame whose payload length can desynchronize the
                // stream, so continue reading subsequent messages.
                continue;
            }
        };
        if let PythonMessage::ResourceFrame(frame) = &mut parsed {
            if frame.byte_length > gpui_python_runtime::audio_stream::MAX_AUDIO_FRAME_BYTES {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python audio frame exceeds maximum size".into(),
                );
                return;
            }
            frame.payload.resize(frame.byte_length, 0);
            if let Err(error) = reader.read_exact(&mut frame.payload) {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    format!("truncated Python audio frame: {error}"),
                );
                return;
            }
            let mut delimiter = [0_u8; 1];
            if reader.read_exact(&mut delimiter).is_err() || delimiter[0] != b'\n' {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python audio frame is missing its delimiter".into(),
                );
                return;
            }
        } else if let PythonMessage::DatasetFrame(frame) = &mut parsed {
            if frame.byte_length > gpui_python_runtime::dataset_frames::MAX_DATASET_FRAME_BYTES {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python dataset frame exceeds maximum size".into(),
                );
                return;
            }
            frame.payload.resize(frame.byte_length, 0);
            if let Err(error) = reader.read_exact(&mut frame.payload) {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    format!("truncated Python dataset frame: {error}"),
                );
                return;
            }
            let mut delimiter = [0_u8; 1];
            if reader.read_exact(&mut delimiter).is_err() || delimiter[0] != b'\n' {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python dataset frame missing its delimiter".into(),
                );
                return;
            }
            if let Err(error) = frame.validate() {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    format!("invalid Python dataset frame: {error}"),
                );
            }
        } else if let PythonMessage::MappedDatasetFrame(frame) = &mut parsed {
            if let Err(error) = prepare_mapped_frame(frame, mmap_config.as_ref()) {
                send_inbound_err(&tx, &budget, &reader_wake, error);
            }
        } else if let PythonMessage::MeshFrame(frame) = &mut parsed {
            let byte_length = frame.payload.len();
            if byte_length > gpui_python_runtime::mesh_frames::MAX_MESH_FRAME_BYTES {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python mesh frame exceeds maximum size".into(),
                );
                return;
            }
            frame.payload.resize(byte_length, 0);
            if let Err(error) = reader.read_exact(&mut frame.payload) {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    format!("truncated Python mesh frame: {error}"),
                );
                return;
            }
            let mut delimiter = [0_u8; 1];
            if reader.read_exact(&mut delimiter).is_err() || delimiter[0] != b'\n' {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    "Python mesh frame is missing its delimiter".into(),
                );
                return;
            }
            if let Err(error) = frame.validate() {
                send_inbound_err(
                    &tx,
                    &budget,
                    &reader_wake,
                    format!("invalid Python mesh frame: {error}"),
                );
                // The payload and delimiter have both been consumed, so the
                // newline-delimited stream is still synchronized. Keep the
                // session alive and allow a later generation or heartbeat to
                // recover after a frame-local validation error.
            }
        }
        let payload_bytes = match &parsed {
            PythonMessage::ResourceFrame(frame) => frame.payload.len(),
            PythonMessage::DatasetFrame(frame) => frame.payload.len(),
            PythonMessage::MeshFrame(frame) => frame.payload.len(),
            _ => 0,
        };
        if !send_inbound(
            &tx,
            &budget,
            &reader_wake,
            inbound_charge(line.len(), payload_bytes),
            Ok(parsed),
        ) {
            break;
        }
    }
    send_inbound_err(
        &tx,
        &budget,
        &reader_wake,
        "Python session stdout closed unexpectedly".into(),
    );
}

pub(super) fn load_python_session_blocking()
-> Result<(PythonAppIr, PythonSession), Box<dyn Error + Send + Sync>> {
    let capabilities = DEFAULT_HOST_CAPABILITIES
        .iter()
        .map(|value| (*value).into())
        .collect();
    complete_python_session_handshake(spawn_python_session()?, capabilities, false)
}

/// Loads the app through the embedded interpreter (mobile hosts) using the
/// same initialize/ready/snapshot handshake as the desktop child process.
#[cfg(all(
    feature = "embedded",
    any(test, target_os = "ios", target_os = "tvos", target_os = "android")
))]
pub(super) fn load_embedded_python_session_blocking(
    script: PathBuf,
    python_paths: Vec<PathBuf>,
) -> Result<(PythonAppIr, PythonSession), Box<dyn Error + Send + Sync>> {
    let capabilities = embedded_capabilities();
    if let Some(parked) = take_parked_embedded_session() {
        match complete_python_session_handshake(parked, capabilities.clone(), true) {
            Ok(value) => return Ok(value),
            Err(error) => {
                eprintln!(
                    "parked Python session reattach failed ({error}); starting a fresh session"
                );
            }
        }
    }
    let session = spawn_embedded_python_session(script, python_paths)?;
    complete_python_session_handshake(session, capabilities, false)
}

/// Session parked by the previous host generation (Android activity
/// recreation), waiting for the next generation to reattach. The pipes
/// stay open and the Python thread stays blocked on read, so Python
/// app state survives the host rebuild.
#[cfg(feature = "embedded")]
#[cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "parking is wired into the Android host only")
)]
static PARKED_EMBEDDED_SESSION: Mutex<Option<PythonSession>> = Mutex::new(None);

/// Park `session` for the next host generation instead of shutting it
/// down. If a session is already parked, this one is dropped (and so
/// shut down) normally: there is only ever one live host generation.
#[cfg(feature = "embedded")]
#[cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "parking is wired into the Android host only")
)]
pub(super) fn park_embedded_session(session: PythonSession) {
    let mut parked = PARKED_EMBEDDED_SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if parked.is_none() {
        *parked = Some(session);
    }
}

#[cfg(feature = "embedded")]
#[cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "parking is wired into the Android host only")
)]
fn take_parked_embedded_session() -> Option<PythonSession> {
    PARKED_EMBEDDED_SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

fn complete_python_session_handshake(
    session: PythonSession,
    capabilities: Vec<String>,
    reattach: bool,
) -> Result<(PythonAppIr, PythonSession), Box<dyn Error + Send + Sync>> {
    let (resource_directory, resource_token) =
        session.mmap_config.as_ref().map_or((None, None), |cfg| {
            (
                Some(cfg.directory.to_string_lossy().into_owned()),
                Some(cfg.token.clone()),
            )
        });
    session.send(&HostMessage::Initialize(
        gpui_python_runtime::session::Initialize {
            session_version: gpui_python_runtime::session::PYTHON_APP_SESSION_VERSION,
            capabilities: capabilities.clone(),
            platform: std::env::consts::OS.into(),
            theme: "system".into(),
            window: gpui_python_runtime::session::WindowMetadata {
                width: 1240.0,
                height: 820.0,
                scale_factor: 1.0,
            },
            resource_directory,
            resource_token,
        },
    ))?;
    let mut before_snapshot = Vec::new();
    loop {
        let (charge, message) = session.recv_charged()?;
        match message? {
            PythonMessage::Ready(ready) => {
                session.inbound.release(charge);
                gpui_python_runtime::session::SessionState::new(capabilities)
                    .validate_ready(&ready)?;
                break;
            }
            // A reattached session may still deliver messages queued
            // before the previous host went away; replay them through
            // the normal message loop like pre-snapshot messages.
            message if reattach => before_snapshot.push((charge, Ok(message))),
            other => {
                return Err(format!("expected Python session ready, received {other:?}").into());
            }
        }
    }
    let app_ir = loop {
        // Keep charges attached: replayed messages stay inside the
        // aggregate inbound budget while they wait in `pending`.
        let (charge, message) = session.recv_charged()?;
        match message? {
            PythonMessage::Snapshot { app_ir } => {
                session.inbound.release(charge);
                app_ir.validate()?;
                break app_ir;
            }
            message => before_snapshot.push((charge, Ok(message))),
        }
    };
    // Re-play startup effects, commands, jobs, and diagnostics through the
    // normal host message loop after the initial UI tree is available.
    session.prepend_messages(before_snapshot);
    Ok((app_ir, session))
}

/// Load and handshake a Python session from an explicit host CLI target.
#[cfg(feature = "showcase")]
pub(crate) fn load_host_session_blocking(
    target: HostCliTarget,
) -> Result<(PythonAppIr, PythonSession), Box<dyn Error + Send + Sync>> {
    let capabilities = DEFAULT_HOST_CAPABILITIES
        .iter()
        .map(|value| (*value).into())
        .collect();
    let session = match target {
        HostCliTarget::ServeStdio => spawn_serve_stdio_session()?,
        HostCliTarget::Script { path, args } => {
            spawn_python_session_with_args(path, &args, true)?
        }
    };
    complete_python_session_handshake(session, capabilities, false)
}

/// Validate the initial snapshot through the same persistent-session
/// handshake used by the interactive host.
#[cfg(feature = "showcase")]
pub(super) fn load_python_app_blocking() -> Result<PythonAppIr, Box<dyn Error + Send + Sync>> {
    let (app, _session) = load_python_session_blocking()?;
    Ok(app)
}

/// Validate the initial snapshot for `gpui-python-host` from an explicit target.
#[cfg(feature = "showcase")]
pub(crate) fn load_host_app_blocking(
    target: HostCliTarget,
) -> Result<PythonAppIr, Box<dyn Error + Send + Sync>> {
    let (app, session) = load_host_session_blocking(target)?;
    if session.is_serve_stdio() {
        let cleanup = session.serve_cleanup_handle();
        drop(session);
        cleanup.finish_sync();
    }
    Ok(app)
}

struct BackgroundFuture<T> {
    result: SharedResult<T>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl<T> Future for BackgroundFuture<T> {
    type Output = Result<T, Box<dyn Error + Send + Sync>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(result) = self.result.lock().unwrap().take() {
            return Poll::Ready(result);
        }
        *self.waker.lock().unwrap() = Some(cx.waker().clone());
        Poll::Pending
    }
}

pub(super) fn load_python_session_async_for_mode(
    standalone_host: bool,
) -> impl Future<Output = Result<(PythonAppIr, PythonSession), Box<dyn Error + Send + Sync>>> {
    let result = Arc::new(Mutex::new(None));
    let waker = Arc::new(Mutex::new(None::<Waker>));
    let result2 = result.clone();
    let waker2 = waker.clone();
    std::thread::spawn(move || {
        let output = if standalone_host {
            parse_host_cli_args(env::args_os().skip(1))
                .map_err(|error| -> Box<dyn Error + Send + Sync> { error.into() })
                .and_then(|target| {
                    let capabilities = DEFAULT_HOST_CAPABILITIES
                        .iter()
                        .map(|value| (*value).into())
                        .collect();
                    let session = match target {
                        HostCliTarget::ServeStdio => spawn_serve_stdio_session_with_io(
                            BufReader::new(io::stdin()),
                            io::stdout(),
                        )?,
                        HostCliTarget::Script { path, args } => {
                            spawn_python_session_with_args(path, &args, true)?
                        }
                    };
                    complete_python_session_handshake(session, capabilities, false)
                })
        } else {
            load_python_session_blocking()
        };
        *result2.lock().unwrap() = Some(output);
        if let Some(w) = waker2.lock().unwrap().take() {
            w.wake();
        }
    });
    BackgroundFuture { result, waker }
}

fn venv_python_candidate(venv_dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = [venv_dir.join("Scripts/python.exe")];
    #[cfg(not(windows))]
    let candidates = [venv_dir.join("bin/python3"), venv_dir.join("bin/python")];
    candidates.into_iter().find(|path| path.exists())
}

fn python_executable_with_env(
    gpui_python: Option<OsString>,
    virtual_env: Option<OsString>,
    cwd: Option<PathBuf>,
    repo: &Path,
) -> OsString {
    if let Some(value) = gpui_python.filter(|value| !value.is_empty()) {
        return value;
    }
    if let Some(venv) = virtual_env
        .filter(|value| !value.is_empty())
        .and_then(|dir| venv_python_candidate(Path::new(&dir)))
    {
        return venv.into_os_string();
    }
    if let Some(cwd_venv) = cwd.and_then(|dir| venv_python_candidate(&dir.join(".venv"))) {
        return cwd_venv.into_os_string();
    }
    if let Some(repo_dot_venv) = venv_python_candidate(&repo.join(".venv")) {
        return repo_dot_venv.into_os_string();
    }
    if let Some(repo_venv) = venv_python_candidate(&repo.join("venv")) {
        return repo_venv.into_os_string();
    }
    #[cfg(windows)]
    {
        OsString::from("python")
    }
    #[cfg(not(windows))]
    {
        OsString::from("python3")
    }
}

pub(super) fn python_executable() -> OsString {
    python_executable_with_env(
        env::var_os("GPUI_PYTHON"),
        env::var_os("VIRTUAL_ENV"),
        env::current_dir().ok(),
        &repo_root(),
    )
}

fn python_path_with_env(
    script: &Path,
    standalone_host: bool,
    existing_pythonpath: Option<OsString>,
    manifest_python: &Path,
) -> OsString {
    let mut paths = Vec::new();
    if !standalone_host && manifest_python.is_dir() {
        paths.push(manifest_python.to_path_buf());
    }
    if let Some(parent) = script.parent() {
        let dir = if parent.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            parent.to_path_buf()
        };
        if !paths.contains(&dir) {
            paths.push(dir);
        }
    }
    if let Some(existing) = existing_pythonpath {
        for entry in env::split_paths(&existing) {
            if !entry.as_os_str().is_empty() && !paths.contains(&entry) {
                paths.push(entry);
            }
        }
    }
    if standalone_host && manifest_python.is_dir() {
        let candidate = manifest_python.to_path_buf();
        if !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    env::join_paths(paths).unwrap_or_else(|_| OsString::new())
}

pub(super) fn python_path_for_mode(script: &Path, standalone_host: bool) -> OsString {
    let manifest_python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("python");
    python_path_with_env(
        script,
        standalone_host,
        env::var_os("PYTHONPATH"),
        &manifest_python,
    )
}

#[cfg(test)]
mod tests {
    /// Receive one inbound message, discarding its budget charge.
    fn recv_message(
        rx: &std::sync::mpsc::Receiver<InboundMessage>,
    ) -> Result<PythonMessage, String> {
        rx.recv()
            .map(|(_, message)| message)
            .expect("inbound channel open")
    }

    use super::*;
    use serde_json::Value;
    use std::io::Cursor;

    struct BlockFirstWrite {
        output: Arc<Mutex<Vec<u8>>>,
        entered: SyncSender<()>,
        release: Receiver<()>,
        blocked: bool,
    }

    impl Write for BlockFirstWrite {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if !self.blocked {
                self.blocked = true;
                let _ = self.entered.send(());
                let _ = self.release.recv();
            }
            self.output
                .lock()
                .map_err(|_| io::Error::other("test output lock poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct CapturedWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| io::Error::other("captured writer lock poisoned"))?
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn outbound_writer_bounds_events_and_emits_ordered_cancel_recovery() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let writer = PythonOutboundWriter::with_writer(BlockFirstWrite {
            output: output.clone(),
            entered: entered_tx,
            release: release_rx,
            blocked: false,
        });
        let sink = PythonEventSink {
            outbound: writer.clone(),
        };
        let dispatch = |index| {
            sink.dispatch(
                "surface",
                "scene2d.event",
                Some("scene2d_event".into()),
                serde_json::json!({"index": index}),
            )
        };

        dispatch(0).expect("first event enters bounded queue");
        entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("writer reached blocked pipe write");
        for index in 1..MAX_OUTBOUND_MESSAGES {
            dispatch(index).expect("event fits bounded queue");
        }
        assert!(dispatch(MAX_OUTBOUND_MESSAGES).is_err());
        release_tx.send(()).expect("release fake child pipe");

        let deadline = Instant::now() + Duration::from_secs(2);
        let lines = loop {
            let output = output.lock().expect("test output lock").clone();
            // Test polling loop over a small buffer; bytecount is not a dependency.
            #[allow(clippy::naive_bytecount)]
            let line_count = output.iter().filter(|byte| **byte == b'\n').count();
            if line_count == MAX_OUTBOUND_MESSAGES + 1 {
                break output
                    .split(|byte| *byte == b'\n')
                    .filter(|line| !line.is_empty())
                    .map(|line| serde_json::from_slice::<Value>(line).expect("JSON line"))
                    .collect::<Vec<_>>();
            }
            assert!(
                Instant::now() < deadline,
                "writer did not finish queued events"
            );
            std::thread::yield_now();
        };
        assert_eq!(lines.len(), MAX_OUTBOUND_MESSAGES + 1);
        for (expected, line) in lines.iter().take(MAX_OUTBOUND_MESSAGES).enumerate() {
            assert_eq!(line["sequence"], expected as u64 + 1);
            assert_eq!(line["id"], format!("event-{:020}", expected + 1));
        }
        assert_eq!(
            lines.last().expect("overflow recovery")["event"],
            "scene2d.cancel_all"
        );
        assert_eq!(
            lines.last().expect("overflow recovery")["id"],
            format!(
                "event-{:020}",
                lines.last().expect("overflow recovery")["sequence"]
                    .as_u64()
                    .expect("recovery sequence")
            )
        );
        assert_eq!(
            lines.last().expect("overflow recovery")["payload"]["reason"],
            "outbound_overflow"
        );
        writer.close();
    }

    #[test]
    fn outbound_event_callback_never_waits_for_queue_lock_and_requests_recovery() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let writer = PythonOutboundWriter::with_writer(CapturedWriter(output.clone()));
        let sink = PythonEventSink {
            outbound: writer.clone(),
        };
        let guard = writer
            .shared
            .state
            .lock()
            .expect("hold queue lock to simulate another producer");
        let (result_tx, result_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = sink.dispatch(
                "board",
                "scene2d.event",
                Some("scene2d_event".into()),
                serde_json::json!({"type": "scene2d.event", "event": {"type": "pointer"}}),
            );
            let _ = result_tx.send(result.map_err(|error| error.to_string()));
        });
        let result = result_rx
            .recv_timeout(Duration::from_millis(100))
            .expect("event callback must return instead of waiting for the queue lock");
        assert!(
            result.is_err(),
            "contended input must be rejected explicitly"
        );
        drop(guard);

        let deadline = Instant::now() + Duration::from_secs(2);
        let recovery = loop {
            let bytes = output.lock().expect("captured output lock").clone();
            if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
                break serde_json::from_slice::<Value>(&bytes[..end])
                    .expect("overflow cancellation event JSON");
            }
            assert!(
                Instant::now() < deadline,
                "contended input should wake the writer and emit cancellation recovery"
            );
            std::thread::yield_now();
        };
        assert_eq!(recovery["sequence"], 1);
        assert_eq!(recovery["event"], "scene2d.cancel_all");
        assert_eq!(recovery["payload"]["reason"], "outbound_overflow");
        writer.close();
    }

    #[test]
    fn python_session_shutdown_handshake_reaps_child_process() {
        let script = env::temp_dir().join(format!(
            "gpui-toolkit-python-shutdown-{}.py",
            std::process::id()
        ));
        let marker = script.with_extension("marker");
        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_file(&marker);
        std::fs::write(
            &script,
            r#"import json
import pathlib
import sys

for line in sys.stdin:
    message = json.loads(line)
    if message.get("type") == "shutdown":
        pathlib.Path(__file__).with_suffix(".marker").write_text("shutdown", encoding="utf-8")
        break
"#,
        )
        .expect("write shutdown probe script");

        let session =
            spawn_python_session_for_script(script.clone()).expect("spawn Python shutdown probe");
        session.shutdown();
        drop(session);

        assert_eq!(
            std::fs::read_to_string(&marker).expect("read shutdown probe marker"),
            "shutdown",
            "host shutdown must reach the persistent Python child before reaping it"
        );
        let _ = std::fs::remove_file(script);
        let _ = std::fs::remove_file(marker);
    }

    #[cfg(feature = "embedded")]
    #[test]
    fn embedded_session_loads_app_through_host_handshake() {
        let script = env::temp_dir().join(format!(
            "gpui-toolkit-python-embedded-{}.py",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&script);
        std::fs::write(
            &script,
            r#"from gpui_toolkit.app import App, section


def build_app():
    return App(
        title="Embedded Host Test",
        sections=[section("main", "Main", {"kind": "text", "id": "label", "text": "hi"})],
    )
"#,
        )
        .expect("write embedded probe script");

        let python_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("python");
        let (app_ir, session) =
            load_embedded_python_session_blocking(script.clone(), vec![python_root])
                .expect("embedded session handshake loads the app");
        assert_eq!(app_ir.title, "Embedded Host Test");

        session.shutdown();
        drop(session);
        let _ = std::fs::remove_file(script);
    }

    #[cfg(feature = "embedded")]
    #[test]
    fn embedded_session_reattaches_through_second_handshake() {
        let script = env::temp_dir().join(format!(
            "gpui-toolkit-python-embedded-reattach-{}.py",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&script);
        std::fs::write(
            &script,
            r#"from gpui_toolkit.app import App, section


def build_app():
    return App(
        title="Embedded Reattach Test",
        sections=[section("main", "Main", {"kind": "text", "id": "label", "text": "hi"})],
    )
"#,
        )
        .expect("write embedded reattach probe script");

        let python_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("python");
        let (app_ir, session) =
            load_embedded_python_session_blocking(script.clone(), vec![python_root])
                .expect("embedded session handshake loads the app");
        assert_eq!(app_ir.title, "Embedded Reattach Test");

        // The next host generation (Android activity recreation) sends a
        // second Initialize on the same pipes; the live Python session
        // must answer with Ready plus a fresh snapshot.
        let (app_ir, session) =
            complete_python_session_handshake(session, embedded_capabilities(), true)
                .expect("reattach handshake reloads the app");
        assert_eq!(app_ir.title, "Embedded Reattach Test");

        session.shutdown();
        drop(session);
        let _ = std::fs::remove_file(script);
    }

    #[test]
    fn dropping_python_session_hands_shutdown_to_background_reaper() {
        let script = env::temp_dir().join(format!(
            "gpui-toolkit-python-drop-{}.py",
            std::process::id()
        ));
        let marker = script.with_extension("marker");
        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_file(&marker);
        std::fs::write(
            &script,
            r#"import json
import pathlib
import sys
import time

for line in sys.stdin:
    message = json.loads(line)
    if message.get("type") == "shutdown":
        time.sleep(0.3)
        pathlib.Path(__file__).with_suffix(".marker").write_text("shutdown", encoding="utf-8")
        break
"#,
        )
        .expect("write asynchronous shutdown probe script");

        let session = spawn_python_session_for_script(script.clone())
            .expect("spawn Python asynchronous shutdown probe");
        let resource_directory = session
            .resource_directory
            .lock()
            .expect("session resource directory lock")
            .as_ref()
            .expect("session owns the private resource directory")
            .path()
            .to_path_buf();
        let started = Instant::now();
        drop(session);
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "dropping a Python session must not wait for the child process"
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        // Poll the *contents*, not just existence: `write_text` creates
        // the file at open() and only flushes on close, so an exists()
        // check can observe an empty file mid-write.
        let mut marker_contents = String::new();
        while marker_contents != "shutdown" && Instant::now() < deadline {
            marker_contents = std::fs::read_to_string(&marker).unwrap_or_default();
            if marker_contents != "shutdown" {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(
            marker_contents, "shutdown",
            "the background reaper should deliver shutdown and let the child exit"
        );
        while resource_directory.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !resource_directory.exists(),
            "the background reaper should remove private mmap files after child exit"
        );
        let _ = std::fs::remove_file(script);
        let _ = std::fs::remove_file(marker);
    }

    #[test]
    fn spawned_python_session_publishes_through_private_mmap_directory() {
        let directory = tempfile::tempdir().unwrap();
        let script = directory.path().join("mmap_probe.py");
        std::fs::write(
            &script,
            r#"import json
import os
import sys

for line in sys.stdin:
    message = json.loads(line)
    if message.get("type") == "initialize":
        payload = b"cross-process-mmap"
        filename = "resource.bin"
        path = os.path.join(os.environ["GPUI_TOOLKIT_RESOURCE_DIR"], filename)
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(payload)
        checksum = 0xCBF29CE484222325
        for byte in payload:
            checksum = ((checksum ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
        print(json.dumps({
            "type": "mapped_dataset_frame",
            "resource_id": "probe",
            "generation": 1,
            "sequence": 0,
            "chunk_count": 1,
            "byte_length": len(payload),
            "schema_fingerprint": "probe-schema",
            "checksum": checksum,
            "filename": filename,
            "session_token": os.environ["GPUI_TOOLKIT_RESOURCE_TOKEN"],
        }), flush=True)
    elif message.get("type") == "shutdown":
        break
"#,
        )
        .unwrap();
        let session = spawn_python_session_for_script(script).unwrap();
        let resource_directory = {
            let directory = session.resource_directory.lock().unwrap();
            directory.as_ref().unwrap().path().to_path_buf()
        };
        session
            .send(&HostMessage::Initialize(
                gpui_python_runtime::session::Initialize {
                    session_version: gpui_python_runtime::session::PYTHON_APP_SESSION_VERSION,
                    capabilities: DEFAULT_HOST_CAPABILITIES
                        .iter()
                        .map(|value| (*value).into())
                        .collect(),
                    platform: std::env::consts::OS.into(),
                    theme: "system".into(),
                    window: gpui_python_runtime::session::WindowMetadata {
                        width: 320.0,
                        height: 200.0,
                        scale_factor: 1.0,
                    },
                    resource_directory: None,
                    resource_token: None,
                },
            ))
            .unwrap();
        let PythonMessage::MappedDatasetFrame(frame) = session.recv().unwrap() else {
            panic!("expected mmap frame from spawned Python process");
        };
        assert_eq!(
            frame.payload.expect("mapped payload").as_slice(),
            b"cross-process-mmap"
        );
        assert_eq!(std::fs::read_dir(&resource_directory).unwrap().count(), 0);
        session.shutdown();
        assert!(
            !resource_directory.exists(),
            "explicit shutdown removes private mmap files after the child exits"
        );
        drop(session);
        assert!(!resource_directory.exists());
    }

    #[test]
    fn inbound_aggregate_budget_bounds_queued_bytes_not_just_count() {
        // 100 small messages through a 256-slot channel: the count bound
        // alone would queue all of them; the byte budget must apply
        // backpressure to the reader thread instead.
        let budget = Arc::new(InboundBudget::new(1024));
        let (tx, rx) = mpsc::sync_channel(MAX_INBOUND_MESSAGES);
        let wake = PythonSessionWake::new();
        let mut stream = String::new();
        for index in 0..100 {
            use std::fmt::Write as _;
            writeln!(stream, "{{\"type\":\"heartbeat\",\"id\":\"hb-{index}\"}}")
                .expect("write to string");
        }
        let stream = stream.into_bytes();
        let reader_budget = budget.clone();
        let reader = std::thread::spawn(move || {
            read_python_messages_with_mmap(Cursor::new(stream), tx, reader_budget, wake, None);
        });
        // Wait for the reader to fill the budget, then verify it is
        // blocked (not finished) with bytes plateaued at the budget.
        let deadline = Instant::now() + Duration::from_secs(5);
        while budget.outstanding_bytes() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(20));
        assert!(
            budget.outstanding_bytes() <= 1024,
            "outstanding {} exceeds the byte budget",
            budget.outstanding_bytes()
        );
        assert!(budget.high_water_bytes() <= 1024);
        assert!(
            !reader.is_finished(),
            "reader must block on the byte budget"
        );
        // Drain: releasing charges lets the reader finish all 100.
        let mut received = 0;
        while received < 100 {
            let (charge, message) = rx.recv().expect("heartbeat");
            budget.release(charge);
            assert!(matches!(message, Ok(PythonMessage::Heartbeat { .. })));
            received += 1;
        }
        reader.join().expect("reader finishes after drain");
        // The reader's final stream-close diagnostic is still queued;
        // draining it returns the budget to zero.
        let (charge, message) = rx.recv().expect("stream-close diagnostic");
        budget.release(charge);
        message.unwrap_err();
        assert_eq!(budget.outstanding_bytes(), 0);
    }

    #[test]
    fn reader_recovers_after_malformed_patch() {
        let (tx, rx) = mpsc::sync_channel(8);
        let wake = PythonSessionWake::new();
        read_python_messages(
            Cursor::new(
                b"{\"type\":\"patch\",\"revision\":\"not-a-number\",\"ops\":[]}\n{\"type\":\"heartbeat\",\"id\":\"after-malformed\"}\n".to_vec(),
            ),
            tx,
            wake,
        );

        let malformed = recv_message(&rx);
        assert!(matches!(
            malformed,
            Err(message) if message.contains("malformed session message")
        ));
        assert_eq!(
            recv_message(&rx),
            Ok(PythonMessage::Heartbeat {
                id: "after-malformed".into()
            })
        );
        assert!(matches!(
            recv_message(&rx),
            Err(message) if message.contains("Python process closed its session stream")
        ));
    }

    #[test]
    fn bounded_control_reader_drains_chunked_oversized_lines_and_recovers() {
        let mut input = vec![b'x'; 4096];
        input.extend_from_slice(b"\nnext\n");
        let mut reader = BufReader::with_capacity(7, Cursor::new(input));
        let mut line = Vec::new();
        assert_eq!(
            read_control_line(&mut reader, &mut line, 32).unwrap(),
            ControlLine::Oversized
        );
        assert!(
            line.capacity() <= 68,
            "reader allocated in proportion to the oversized line"
        );
        assert_eq!(
            read_control_line(&mut reader, &mut line, 32).unwrap(),
            ControlLine::Message
        );
        assert_eq!(line, b"next\n");
        assert_eq!(
            read_control_line(&mut reader, &mut line, 32).unwrap(),
            ControlLine::End
        );
    }

    #[test]
    fn bounded_control_reader_handles_unterminated_input_and_crlf_boundary() {
        let mut reader = BufReader::with_capacity(3, Cursor::new(vec![b'x'; 4096]));
        let mut line = Vec::new();
        assert_eq!(
            read_control_line(&mut reader, &mut line, 16).unwrap(),
            ControlLine::Oversized
        );
        assert!(line.len() <= 18 && line.capacity() <= 36);
        let mut reader = BufReader::with_capacity(3, Cursor::new(b"12345678\r\n"));
        assert_eq!(
            read_control_line(&mut reader, &mut line, 8).unwrap(),
            ControlLine::Message
        );
        assert_eq!(line, b"12345678\r\n");
    }

    #[test]
    fn stderr_history_is_bounded_in_bytes_and_entries() {
        let mut log = StderrLog::default();
        for _ in 0..2000 {
            log.push("x".repeat(MAX_STDERR_LINE_BYTES));
        }
        assert!(log.bytes <= MAX_STDERR_BYTES);
        assert!(log.lines.len() <= MAX_STDERR_LINES);
        assert_eq!(log.bytes, log.lines.iter().map(String::len).sum::<usize>());
        let before = log.bytes;
        log.push("x".repeat(MAX_STDERR_BYTES + 1));
        assert_eq!(log.bytes, before);
    }

    #[test]
    fn stale_patch_does_not_block_later_session_messages() {
        let (tx, rx) = mpsc::sync_channel(8);
        let wake = PythonSessionWake::new();
        read_python_messages(
            Cursor::new(
                b"{\"type\":\"patch\",\"revision\":1,\"ops\":[]}\n{\"type\":\"patch\",\"revision\":1,\"ops\":[]}\n{\"type\":\"heartbeat\",\"id\":\"after-stale\"}\n"
                    .to_vec(),
            ),
            tx,
            wake,
        );

        let mut state = gpui_python_runtime::session::SessionState::new(vec!["patches".into()]);
        let first = recv_message(&rx).expect("valid first patch");
        let second = recv_message(&rx).expect("parsed stale patch");
        let PythonMessage::Patch(first) = first else {
            panic!("expected first patch");
        };
        let PythonMessage::Patch(second) = second else {
            panic!("expected stale patch");
        };
        state
            .apply_patch_revision(&first)
            .expect("first patch accepted");
        assert!(matches!(
            state.apply_patch_revision(&second),
            Err(gpui_python_runtime::session::SessionError::StaleRevision { .. })
        ));
        assert_eq!(
            recv_message(&rx),
            Ok(PythonMessage::Heartbeat {
                id: "after-stale".into()
            })
        );
    }

    #[test]
    fn reader_recovers_after_a_consumed_invalid_mesh_frame() {
        let (tx, rx) = mpsc::sync_channel(8);
        let wake = PythonSessionWake::new();
        let header = serde_json::json!({
            "type": "mesh_frame",
            "resource_id": "field",
            "generation": 1,
            "sequence": 0,
            "chunk_count": 1,
            "kind": "field",
            "dtype": "u64le",
            "shape": [2],
            "byte_length": 8,
            "checksum": 0,
        });
        let mut stream = serde_json::to_vec(&header).unwrap();
        stream.extend_from_slice(b"\n12345678\n");
        stream.extend_from_slice(b"{\"type\":\"heartbeat\",\"id\":\"after-frame\"}\n");

        read_python_messages(Cursor::new(stream), tx, wake);

        let malformed = recv_message(&rx);
        assert!(matches!(
            malformed,
            Err(message) if message.contains("invalid Python mesh frame")
        ));
        let forwarded = recv_message(&rx);
        assert!(matches!(
            forwarded,
            Ok(PythonMessage::MeshFrame(frame)) if frame.validate().is_err()
        ));
        assert_eq!(
            recv_message(&rx),
            Ok(PythonMessage::Heartbeat {
                id: "after-frame".into()
            })
        );
    }

    #[test]
    fn reader_preserves_audio_frame_payload_and_following_drop_resource() {
        let (tx, rx) = mpsc::sync_channel(8);
        let wake = PythonSessionWake::new();
        let header = serde_json::json!({
            "type": "resource_frame",
            "resource_id": "meter",
            "generation": 3,
            "sequence": 1,
            "frame_kind": "meter",
            "byte_length": 4,
            "shape": [1, 1],
            "dtype": "f32",
            "byte_order": "little",
            "finite_policy": "drop_frame",
            "coalesce": "latest",
            "sample_rate": 48_000.0,
            "attack_ms": 10.0,
            "release_ms": 120.0,
        });
        let mut stream = serde_json::to_vec(&header).unwrap();
        stream.extend_from_slice(b"\n");
        stream.extend_from_slice(&1.25_f32.to_le_bytes());
        stream.extend_from_slice(b"\n");
        stream
            .extend_from_slice(br#"{"type":"drop_resource","resource_id":"meter","generation":3}"#);
        stream.extend_from_slice(b"\n");

        read_python_messages(Cursor::new(stream), tx, wake);

        let Ok(PythonMessage::ResourceFrame(frame)) = recv_message(&rx) else {
            panic!("expected audio resource frame");
        };
        assert_eq!(frame.resource_id, "meter");
        assert_eq!(frame.generation, 3);
        assert_eq!(frame.payload, 1.25_f32.to_le_bytes());
        assert_eq!(
            recv_message(&rx),
            Ok(PythonMessage::DropResource {
                resource_id: "meter".into(),
                generation: 3,
            })
        );
    }

    #[test]
    fn reader_maps_session_resource_and_unlinks_publication_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("resource.bin");
        let payload = b"mapped-values";
        std::fs::write(&path, payload).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        let config = MmapSessionConfig {
            directory: directory.path().to_path_buf(),
            token: "session-token".into(),
        };
        let header = serde_json::json!({
            "type": "mapped_dataset_frame",
            "resource_id": "events",
            "generation": 4,
            "sequence": 0,
            "chunk_count": 1,
            "byte_length": payload.len(),
            "schema_fingerprint": "events-v4",
            "checksum": gpui_python_runtime::dataset_frames::DatasetFrame::checksum(payload),
            "filename": "resource.bin",
            "session_token": "session-token",
        });
        let mut stream = serde_json::to_vec(&header).unwrap();
        stream.push(b'\n');
        let (tx, rx) = mpsc::sync_channel(4);
        read_python_messages_with_mmap(
            Cursor::new(stream),
            tx,
            Arc::new(InboundBudget::new(MAX_INBOUND_BYTES)),
            PythonSessionWake::new(),
            Some(config),
        );

        let Ok(PythonMessage::MappedDatasetFrame(frame)) = recv_message(&rx) else {
            panic!("expected mapped dataset frame");
        };
        assert_eq!(
            frame.payload.expect("mapped payload").as_slice(),
            payload.as_slice()
        );
        assert!(!path.exists());
    }

    #[test]
    fn reader_rejects_mmap_frame_from_another_session() {
        let directory = tempfile::tempdir().unwrap();
        let header = serde_json::json!({
            "type": "mapped_dataset_frame",
            "resource_id": "events",
            "generation": 1,
            "sequence": 0,
            "chunk_count": 1,
            "byte_length": 8,
            "schema_fingerprint": "events-v1",
            "checksum": 0,
            "filename": "resource.bin",
            "session_token": "foreign-token",
        });
        let mut stream = serde_json::to_vec(&header).unwrap();
        stream.push(b'\n');
        let (tx, rx) = mpsc::sync_channel(4);
        read_python_messages_with_mmap(
            Cursor::new(stream),
            tx,
            Arc::new(InboundBudget::new(MAX_INBOUND_BYTES)),
            PythonSessionWake::new(),
            Some(MmapSessionConfig {
                directory: directory.path().to_path_buf(),
                token: "local-token".into(),
            }),
        );
        assert!(matches!(
            recv_message(&rx),
            Err(message) if message.contains("session token does not match")
        ));
        assert!(matches!(
            recv_message(&rx),
            Ok(PythonMessage::MappedDatasetFrame(frame)) if frame.payload.is_none()
        ));
    }

    #[test]
    fn outbound_idle_poll_interval_backs_off_and_clamps() {
        let mut interval = OUTBOUND_IDLE_POLL_INITIAL;
        assert_eq!(interval, Duration::from_millis(10));
        interval = next_idle_poll_interval(interval);
        assert_eq!(interval, Duration::from_millis(20));
        interval = next_idle_poll_interval(interval);
        assert_eq!(interval, Duration::from_millis(40));
        for _ in 0..8 {
            interval = next_idle_poll_interval(interval);
        }
        assert_eq!(interval, OUTBOUND_IDLE_POLL_MAX);
    }

    #[test]
    fn in_process_send_charges_real_message_and_payload_bytes() {
        let (session, handle) = new_in_process_session(|_| {});
        let payload = vec![0xAB_u8; 4096];
        let checksum = gpui_python_runtime::dataset_frames::DatasetFrame::checksum(&payload);
        let frame = gpui_python_runtime::dataset_frames::DatasetFrame {
            resource_id: "res".into(),
            generation: 1,
            sequence: 0,
            chunk_count: 1,
            byte_length: payload.len(),
            schema_fingerprint: "fp".into(),
            checksum,
            payload,
        };
        let message = PythonMessage::DatasetFrame(frame);
        let expected_charge = in_process_message_charge(&message);
        assert!(
            expected_charge > 4096 + 256,
            "charge must reflect binary payload and header bytes, got {expected_charge}"
        );
        handle.send(message).expect("send in-process message");
        assert_eq!(handle.inbound.outstanding_bytes(), expected_charge);
        let received = session.try_recv();
        assert!(matches!(received, Some(Ok(PythonMessage::DatasetFrame(_)))));
        assert_eq!(handle.inbound.outstanding_bytes(), 0);
    }

    #[test]
    fn host_cli_arg_parsing_rejects_empty_and_forwards_trailing_args() {
        assert!(parse_host_cli_args(Vec::<OsString>::new()).is_err());
        assert_eq!(
            parse_host_cli_args([OsString::from("--gpui-serve")]),
            Ok(HostCliTarget::ServeStdio)
        );
        assert!(
            parse_host_cli_args([OsString::from("--gpui-serve"), OsString::from("extra")]).is_err()
        );
        assert_eq!(
            parse_host_cli_args([
                OsString::from("my_app.py"),
                OsString::from("--preset"),
                OsString::from("dark"),
            ]),
            Ok(HostCliTarget::Script {
                path: PathBuf::from("my_app.py"),
                args: vec![OsString::from("--preset"), OsString::from("dark")],
            })
        );
        // Strips a single optional `--` separator only.
        assert_eq!(
            parse_host_cli_args([
                OsString::from("my_app.py"),
                OsString::from("--"),
                OsString::from("--"),
                OsString::from("--flag"),
            ]),
            Ok(HostCliTarget::Script {
                path: PathBuf::from("my_app.py"),
                args: vec![OsString::from("--"), OsString::from("--flag")],
            })
        );
        // Showcase CLI keeps default_showcase_path() fallback when empty.
        assert_eq!(
            parse_showcase_cli_args(Vec::<OsString>::new()),
            HostCliTarget::Script {
                path: default_showcase_path(),
                args: Vec::new(),
            }
        );
    }

    #[test]
    fn python_executable_and_python_path_honor_venv_and_standalone_ordering() {
        let dir = tempfile::tempdir().unwrap();
        let venv = dir.path().join("custom_venv");
        let cwd = dir.path().join("project");
        let repo = dir.path().join("repo");
        let script = cwd.join("apps/demo.py");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        let manifest_python = dir.path().join("manifest_python");

        #[cfg(windows)]
        let (venv_bin, cwd_venv_bin) = (
            venv.join("Scripts/python.exe"),
            cwd.join(".venv/Scripts/python.exe"),
        );
        #[cfg(not(windows))]
        let (venv_bin, cwd_venv_bin) = (
            venv.join("bin/python3"),
            cwd.join(".venv/bin/python3"),
        );
        std::fs::create_dir_all(venv_bin.parent().unwrap()).unwrap();
        std::fs::write(&venv_bin, b"").unwrap();
        std::fs::create_dir_all(cwd_venv_bin.parent().unwrap()).unwrap();
        std::fs::write(&cwd_venv_bin, b"").unwrap();

        assert_eq!(
            python_executable_with_env(
                Some(OsString::from("/explicit/python")),
                Some(venv.as_os_str().to_os_string()),
                Some(cwd.clone()),
                &repo,
            ),
            OsString::from("/explicit/python")
        );
        assert_eq!(
            python_executable_with_env(
                None,
                Some(venv.as_os_str().to_os_string()),
                Some(cwd.clone()),
                &repo,
            ),
            venv_bin.as_os_str()
        );
        assert_eq!(
            python_executable_with_env(None, None, Some(cwd.clone()), &repo),
            cwd_venv_bin.as_os_str()
        );

        let user_pp = dir.path().join("user_site");
        let joined_missing_manifest = python_path_with_env(
            &script,
            true,
            Some(user_pp.as_os_str().to_os_string()),
            &manifest_python,
        );
        let entries: Vec<PathBuf> = env::split_paths(&joined_missing_manifest).collect();
        assert_eq!(entries, vec![script.parent().unwrap().to_path_buf(), user_pp.clone()]);

        std::fs::create_dir_all(&manifest_python).unwrap();
        let joined_standalone = python_path_with_env(
            &script,
            true,
            Some(user_pp.as_os_str().to_os_string()),
            &manifest_python,
        );
        let standalone_entries: Vec<PathBuf> = env::split_paths(&joined_standalone).collect();
        assert_eq!(
            standalone_entries,
            vec![
                script.parent().unwrap().to_path_buf(),
                user_pp.clone(),
                manifest_python.clone(),
            ]
        );

        let joined_showcase = python_path_with_env(
            &script,
            false,
            Some(user_pp.as_os_str().to_os_string()),
            &manifest_python,
        );
        let showcase_entries: Vec<PathBuf> = env::split_paths(&joined_showcase).collect();
        assert_eq!(
            showcase_entries,
            vec![
                manifest_python,
                script.parent().unwrap().to_path_buf(),
                user_pp,
            ]
        );
    }

    #[test]
    fn serve_stdio_handshake_sends_initialize_handles_eof_and_cleans_up_synchronously() {
        let ready = serde_json::json!({
            "type": "ready",
            "session_version": gpui_python_runtime::session::PYTHON_APP_SESSION_VERSION,
            "capabilities": ["events", "patches", "resource_mmap_frames"],
        });
        let snapshot = serde_json::json!({
            "type": "snapshot",
            "app_ir": {
                "title": "Serve App",
                "chrome": "none",
                "sections": [{
                    "id": "main",
                    "label": "Main",
                    "content": {"kind": "text", "id": "txt", "text": "hello"}
                }]
            }
        });
        let mut input = serde_json::to_vec(&ready).unwrap();
        input.push(b'\n');
        input.extend_from_slice(&serde_json::to_vec(&snapshot).unwrap());
        input.push(b'\n');
        // Input immediately hits EOF after snapshot.

        let output = Arc::new(Mutex::new(Vec::new()));
        let session = spawn_serve_stdio_session_with_io(
            Cursor::new(input),
            CapturedWriter(output.clone()),
        )
        .expect("spawn serve stdio session");
        assert!(session.is_serve_stdio());
        let cleanup = session.serve_cleanup_handle();

        let resource_dir = session
            .resource_directory
            .lock()
            .unwrap()
            .as_ref()
            .expect("serve stdio owns resource directory")
            .path()
            .to_path_buf();
        assert!(resource_dir.exists());

        let capabilities = DEFAULT_HOST_CAPABILITIES
            .iter()
            .map(|value| (*value).into())
            .collect();
        let (app_ir, session) =
            complete_python_session_handshake(session, capabilities, false)
                .expect("serve handshake completes");
        assert_eq!(app_ir.title, "Serve App");
        assert_eq!(
            app_ir.chrome,
            Some(gpui_python_runtime::ui_ir::AppChromeMode::None)
        );

        // Wait briefly for the reader thread to report stdin EOF.
        let deadline = Instant::now() + Duration::from_secs(2);
        let eof_error = loop {
            if let Some(Err(msg)) = session.try_recv() {
                break msg;
            }
            assert!(Instant::now() < deadline, "stdin EOF was not observed");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(eof_error, "Python process closed its session stream");

        // Dropping session in ServeStdio mode synchronously flushes Shutdown
        // and removes TempDir before returning.
        drop(session);
        cleanup.finish_sync();
        assert!(
            !resource_dir.exists(),
            "TempDir must be cleaned up synchronously before return"
        );

        let lines: Vec<Value> = output
            .lock()
            .unwrap()
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice::<Value>(line).expect("valid HostMessage JSON"))
            .collect();
        assert_eq!(lines.len(), 2, "expected Initialize and Shutdown: {lines:?}");
        assert_eq!(lines[0]["type"], "initialize");
        assert_eq!(
            lines[0]["resource_directory"].as_str(),
            Some(resource_dir.to_string_lossy().as_ref())
        );
        assert!(
            lines[0]["resource_token"]
                .as_str()
                .is_some_and(|token| !token.is_empty())
        );
        assert_eq!(lines[1]["type"], "shutdown");
    }
}
