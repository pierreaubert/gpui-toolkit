//! Minimal host parameter bridge for the AU platform backend.
//!
//! A full `AUParameterTree`/`AUPreset`/`fullState` implementation needs
//! `AudioToolbox` observer tokens and preset plists on the Swift side. This
//! module is the Rust half of that bridge:
//!
//! - [`AuParameter`] — one realtime-safe float parameter. The value lives in
//!   an atomic (f32 bits), so the audio thread can `get`/`set` without
//!   taking a lock.
//! - [`AuParameterTree`] — an owned set of parameters with observer fan-out,
//!   exposed to Swift through the `gpui_au_parameter_*` FFI functions.
//! - [`AuFullState`] — a versioned little-endian byte encoding of an
//!   id/value snapshot (the `fullState` analogue) with strict decoding.
//!
//! `AuWindow` owns a tree pre-populated with
//! [`AuParameterTree::with_default_plugin_params`] (gain + bypass
//! placeholders); hosts extend it with [`AuParameterTree::add_parameter`].

use parking_lot::Mutex;
use smallvec::SmallVec;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Magic bytes `"AUP1"` identifying an [`AuFullState`] payload.
pub const AU_STATE_MAGIC: u32 = 0x31505541;
/// Current [`AuFullState`] encoding version.
pub const AU_STATE_VERSION: u32 = 1;
/// Upper bound on decoded entry counts; rejects corrupt/oversized buffers.
pub const AU_STATE_MAX_ENTRIES: u32 = 4096;

/// Errors from parameter registration and lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuParamError {
    /// No parameter with this id is registered.
    UnknownParameter(u32),
    /// A parameter with this id is already registered.
    DuplicateParameter(u32),
    /// `min > max`, or a bound/default is not finite.
    InvalidRange { id: u32 },
}

impl fmt::Display for AuParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuParamError::UnknownParameter(id) => write!(f, "unknown AU parameter id {id}"),
            AuParamError::DuplicateParameter(id) => {
                write!(f, "duplicate AU parameter id {id}")
            }
            AuParamError::InvalidRange { id } => {
                write!(f, "invalid range for AU parameter id {id}")
            }
        }
    }
}

impl std::error::Error for AuParamError {}

/// Errors from [`AuFullState::decode`] and [`AuParameterTree::restore_state`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuStateError {
    /// Nothing to decode.
    Empty,
    /// Wrong magic bytes (not an AU state payload).
    BadMagic { expected: u32, found: u32 },
    /// Payload was written by a newer, incompatible encoder.
    UnsupportedVersion { version: u32 },
    /// Buffer ends mid-record.
    Truncated { needed: usize, available: usize },
    /// Entry count exceeds [`AU_STATE_MAX_ENTRIES`].
    TooManyEntries { count: u32 },
    /// Unexpected extra bytes follow the declared entries.
    TrailingBytes { expected: usize, actual: usize },
}

impl fmt::Display for AuStateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuStateError::Empty => write!(f, "empty AU state payload"),
            AuStateError::BadMagic { expected, found } => {
                write!(f, "bad AU state magic {found:#x} (expected {expected:#x})")
            }
            AuStateError::UnsupportedVersion { version } => {
                write!(f, "unsupported AU state version {version}")
            }
            AuStateError::Truncated { needed, available } => write!(
                f,
                "truncated AU state payload (needed {needed} bytes, have {available})"
            ),
            AuStateError::TooManyEntries { count } => {
                write!(f, "AU state payload has too many entries ({count})")
            }
            AuStateError::TrailingBytes { expected, actual } => write!(
                f,
                "trailing bytes in AU state payload (expected {expected} bytes, got {actual})"
            ),
        }
    }
}

impl std::error::Error for AuStateError {}

/// One realtime-safe float parameter.
///
/// Values are stored as f32 bits in an atomic: the audio thread's `get`/`set`
/// path never locks. Observer notifications are latched atomically via
/// `observer_dirty` and drained on the UI thread by [`AuParameterTree::poll_observers`].
#[derive(Debug)]
pub struct AuParameter {
    id: u32,
    name: String,
    min_value: f32,
    max_value: f32,
    default_value: f32,
    value_bits: AtomicU32,
    observer_dirty: AtomicBool,
}

impl AuParameter {
    /// Create a parameter, clamping an out-of-range default into `[min, max]`.
    pub fn new(
        id: u32,
        name: impl Into<String>,
        min_value: f32,
        max_value: f32,
        default_value: f32,
    ) -> Result<Self, AuParamError> {
        if !min_value.is_finite() || !max_value.is_finite() || !default_value.is_finite() {
            return Err(AuParamError::InvalidRange { id });
        }
        if min_value > max_value {
            return Err(AuParamError::InvalidRange { id });
        }
        let clamped = default_value.clamp(min_value, max_value);
        Ok(Self {
            id,
            name: name.into(),
            min_value,
            max_value,
            default_value: clamped,
            value_bits: AtomicU32::new(clamped.to_bits()),
            observer_dirty: AtomicBool::new(false),
        })
    }

    /// Stable numeric id used by the host (`AUParameter.address` analogue).
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Display name shown by the host.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn min_value(&self) -> f32 {
        self.min_value
    }

    pub fn max_value(&self) -> f32 {
        self.max_value
    }

    pub fn default_value(&self) -> f32 {
        self.default_value
    }

    /// Current value (lock-free, `Acquire` synchronized with audio-thread writes).
    pub fn get(&self) -> f32 {
        f32::from_bits(self.value_bits.load(Ordering::Acquire))
    }

    /// Store a value, clamped to `[min, max]`. Non-finite inputs are ignored
    /// (the current value is kept). Returns the stored value.
    pub fn set(&self, value: f32) -> f32 {
        self.set_with_changed(value).0
    }

    fn set_with_changed(&self, value: f32) -> (f32, bool) {
        if !value.is_finite() {
            return (
                f32::from_bits(self.value_bits.load(Ordering::Acquire)),
                false,
            );
        }
        let stored = value.clamp(self.min_value, self.max_value);
        let next = stored.to_bits();
        let prev = self.value_bits.swap(next, Ordering::Release);
        (stored, prev != next)
    }

    /// Current value scaled to `0..=1` across `[min, max]`.
    /// A degenerate (`min == max`) parameter reports `0.0`.
    pub fn normalized(&self) -> f32 {
        let span = self.max_value - self.min_value;
        if span <= 0.0 {
            return 0.0;
        }
        ((self.get() - self.min_value) / span).clamp(0.0, 1.0)
    }

    /// Store a `0..=1` value scaled across `[min, max]`.
    /// Returns the stored (unscaled) value.
    pub fn set_normalized(&self, normalized: f32) -> f32 {
        if !normalized.is_finite() {
            return self.get();
        }
        let span = self.max_value - self.min_value;
        if span <= 0.0 {
            return self.set(self.min_value);
        }
        self.set(self.min_value + normalized.clamp(0.0, 1.0) * span)
    }
}

/// Observer callback invoked on the UI/polling thread after a value update.
type AuParamObserver = Arc<dyn Fn(u32, f32) + Send + Sync + 'static>;

const OBSERVER_RING_CAPACITY: usize = 256;
const OBSERVER_RING_MASK: usize = OBSERVER_RING_CAPACITY - 1;
const OBSERVER_RING_MAX_CAS_RETRIES: usize = 8;

struct ParamObserverSlot {
    seq: AtomicUsize,
    id: AtomicU32,
}

/// Bounded wait-free MPMC sequence ring for dirty parameter IDs.
///
/// Producers perform zero locks and zero heap allocations; if the ring is full
/// or contended past [`OBSERVER_RING_MAX_CAS_RETRIES`], `try_push` returns
/// `false` so the tree latches `observer_overflow` for a lossless UI rescan.
struct ParamObserverRing {
    slots: [ParamObserverSlot; OBSERVER_RING_CAPACITY],
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl ParamObserverRing {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|idx| ParamObserverSlot {
                seq: AtomicUsize::new(idx),
                id: AtomicU32::new(0),
            }),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn has_pending(&self) -> bool {
        self.head.load(Ordering::Acquire) != self.tail.load(Ordering::Acquire)
    }

    fn try_push(&self, id: u32) -> bool {
        let mut pos = self.tail.load(Ordering::Relaxed);
        for _ in 0..OBSERVER_RING_MAX_CAS_RETRIES {
            let slot = &self.slots[pos & OBSERVER_RING_MASK];
            let seq = slot.seq.load(Ordering::Acquire);
            let diff = seq.wrapping_sub(pos) as isize;
            match diff.cmp(&0) {
                std::cmp::Ordering::Equal => {
                    match self.tail.compare_exchange_weak(
                        pos,
                        pos.wrapping_add(1),
                        Ordering::AcqRel,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => {
                            slot.id.store(id, Ordering::Relaxed);
                            slot.seq.store(pos.wrapping_add(1), Ordering::Release);
                            return true;
                        }
                        Err(observed) => pos = observed,
                    }
                }
                std::cmp::Ordering::Less => return false,
                std::cmp::Ordering::Greater => {
                    std::hint::spin_loop();
                    pos = self.tail.load(Ordering::Relaxed);
                }
            }
        }
        false
    }

    fn try_pop(&self) -> Option<u32> {
        let mut pos = self.head.load(Ordering::Relaxed);
        loop {
            let slot = &self.slots[pos & OBSERVER_RING_MASK];
            let seq = slot.seq.load(Ordering::Acquire);
            let diff = seq.wrapping_sub(pos.wrapping_add(1)) as isize;
            match diff.cmp(&0) {
                std::cmp::Ordering::Equal => {
                    match self.head.compare_exchange_weak(
                        pos,
                        pos.wrapping_add(1),
                        Ordering::AcqRel,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => {
                            let id = slot.id.load(Ordering::Relaxed);
                            slot.seq
                                .store(pos.wrapping_add(OBSERVER_RING_CAPACITY), Ordering::Release);
                            return Some(id);
                        }
                        Err(observed) => pos = observed,
                    }
                }
                std::cmp::Ordering::Less => return None,
                std::cmp::Ordering::Greater => {
                    std::hint::spin_loop();
                    pos = self.head.load(Ordering::Relaxed);
                }
            }
        }
    }
}

/// Immutable lock-free parameter index swapped on `add_parameter`.
///
/// Dense ids `< DENSE_CAP` resolve in O(1); arbitrary sparse ids resolve in
/// O(log N) via `sorted_by_id`. Retired tables are reclaimed immediately as
/// soon as no real-time reader holds an active lookup guard (`active_readers == 0`),
/// preventing O(N^2) memory retention across N registrations while keeping
/// audio-thread lookups wait-free (no locks, no allocations).
struct ParamLookup {
    dense: Vec<Option<Arc<AuParameter>>>,
    sorted_by_id: Vec<Arc<AuParameter>>,
}

impl ParamLookup {
    const DENSE_CAP: u32 = 256;

    fn empty() -> Self {
        Self {
            dense: Vec::new(),
            sorted_by_id: Vec::new(),
        }
    }

    /// Next table with `param` inserted. Clones both vectors (O(N)
    /// Arc bumps) but keeps them ordered incrementally: no re-sort and
    /// no full rescan per registration. The caller rejects duplicates
    /// first, so the binary-search position is always a fresh slot.
    fn inserted(&self, param: &Arc<AuParameter>) -> Self {
        let mut dense = self.dense.clone();
        if param.id() < Self::DENSE_CAP {
            let slot = param.id() as usize;
            if slot >= dense.len() {
                dense.resize(slot + 1, None);
            }
            dense[slot] = Some(Arc::clone(param));
        }
        let mut sorted_by_id = self.sorted_by_id.clone();
        let position = sorted_by_id
            .binary_search_by_key(&param.id(), |p| p.id())
            .unwrap_or_else(|slot| slot);
        sorted_by_id.insert(position, Arc::clone(param));
        Self {
            dense,
            sorted_by_id,
        }
    }

    /// Next table with a batch of validated, non-duplicate parameters inserted
    /// in a single O((N + M) log(N + M)) rebuild.
    fn inserted_batch(&self, params: &[Arc<AuParameter>]) -> Self {
        let mut dense = self.dense.clone();
        let mut max_dense: Option<usize> = None;
        for param in params {
            if param.id() < Self::DENSE_CAP {
                let slot = param.id() as usize;
                max_dense = Some(max_dense.map_or(slot, |prev| prev.max(slot)));
            }
        }
        if let Some(max_slot) = max_dense
            && max_slot >= dense.len()
        {
            dense.resize(max_slot + 1, None);
        }
        for param in params {
            if param.id() < Self::DENSE_CAP {
                dense[param.id() as usize] = Some(Arc::clone(param));
            }
        }
        let mut sorted_by_id = Vec::with_capacity(self.sorted_by_id.len() + params.len());
        sorted_by_id.extend(self.sorted_by_id.iter().cloned());
        sorted_by_id.extend(params.iter().cloned());
        sorted_by_id.sort_unstable_by_key(|p| p.id());
        Self {
            dense,
            sorted_by_id,
        }
    }

    #[inline]
    fn find(&self, id: u32) -> Option<&AuParameter> {
        if let Some(slot) = self.dense.get(id as usize) {
            return slot.as_deref();
        }
        if id < Self::DENSE_CAP {
            return None;
        }
        self.sorted_by_id
            .binary_search_by_key(&id, |p| p.id())
            .ok()
            .map(|ix| self.sorted_by_id[ix].as_ref())
    }
}

struct ParamTreeWriter {
    in_order: Vec<Arc<AuParameter>>,
    retired: Vec<*mut ParamLookup>,
}

// SAFETY: `retired` holds exclusively owned heap `ParamLookup` allocations
// containing `Arc<AuParameter>` (`Send + Sync`); they are freed only once
// unreachable by any active reader or in `Drop`.
unsafe impl Send for ParamTreeWriter {}

/// Active-reader guard keeping the loaded [`ParamLookup`] table live for the
/// duration of a wait-free lookup without locking `writer`.
struct LookupGuard<'a> {
    tree: &'a AuParameterTree,
    lookup: &'a ParamLookup,
}

impl std::ops::Deref for LookupGuard<'_> {
    type Target = ParamLookup;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.lookup
    }
}

impl Drop for LookupGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.tree.active_readers.fetch_sub(1, Ordering::Release);
    }
}

/// Owned set of [`AuParameter`]s with wait-free audio-thread lookup/writes
/// and deferred UI-thread observer fan-out.
///
/// Audio/automation threads call [`get_value`](Self::get_value) and
/// [`set_value`](Self::set_value) without locking or allocating: parameter
/// lookup reads an atomic table (`O(1)` for dense ids `< 256`, `O(log N)` for
/// sparse ids) under a wait-free active-reader guard, mutates `AtomicU32`
/// value bits with `Release`/`Acquire` ordering, and latches dirty parameter
/// notifications into a bounded wait-free [`ParamObserverRing`] (falling back
/// to `observer_overflow` if full or contended).
///
/// Registered observers execute on the host UI thread when
/// [`poll_observers`](Self::poll_observers) drains pending updates; observer
/// callbacks are snapshotted into a local `SmallVec` before releasing
/// `self.observers`, so observers may safely call `observe`, `remove_observer`,
/// `get_value`, or `set_value` reentrantly without deadlocking.
pub struct AuParameterTree {
    lookup: AtomicPtr<ParamLookup>,
    active_readers: AtomicUsize,
    writer: Mutex<ParamTreeWriter>,
    observers: Mutex<Vec<(u64, AuParamObserver)>>,
    observer_count: AtomicUsize,
    next_observer: AtomicU64,
    observer_ring: ParamObserverRing,
    observer_overflow: AtomicBool,
    /// Monotonic counter bumped lock-free on parameter registration or value
    /// change so the UI frame pump can detect real-time audio/automation
    /// updates in O(1) without registering a locking observer.
    change_generation: AtomicU64,
}

impl Drop for AuParameterTree {
    fn drop(&mut self) {
        let current = *self.lookup.get_mut();
        if !current.is_null() {
            // SAFETY: `current` was allocated with `Box::into_raw` and `&mut self`
            // guarantees no concurrent readers remain.
            unsafe {
                drop(Box::from_raw(current));
            }
        }
        for retired in self.writer.get_mut().retired.drain(..) {
            // SAFETY: each retired lookup table was allocated once via `Box::into_raw`.
            unsafe {
                drop(Box::from_raw(retired));
            }
        }
    }
}

impl Default for AuParameterTree {
    fn default() -> Self {
        Self::new()
    }
}

impl AuParameterTree {
    /// Empty tree.
    pub fn new() -> Self {
        let initial = Box::into_raw(Box::new(ParamLookup::empty()));
        Self {
            lookup: AtomicPtr::new(initial),
            active_readers: AtomicUsize::new(0),
            writer: Mutex::new(ParamTreeWriter {
                in_order: Vec::new(),
                retired: Vec::new(),
            }),
            observers: Mutex::new(Vec::new()),
            observer_count: AtomicUsize::new(0),
            next_observer: AtomicU64::new(1),
            observer_ring: ParamObserverRing::new(),
            observer_overflow: AtomicBool::new(false),
            change_generation: AtomicU64::new(0),
        }
    }

    /// Tree with the standard placeholder pair every plugin starts with:
    /// id `0` (`"gain"`, `0..=1`, default `0.8`) and id `1` (`"bypass"`,
    /// `0..=1`, default `0.0`). Hosts replace or extend these with
    /// [`AuParameterTree::add_parameter`].
    pub fn with_default_plugin_params() -> Self {
        let tree = Self::new();
        // Bounds are valid by construction; a failure here is a bug.
        tree.add_parameter(0, "gain", 0.0, 1.0, 0.8)
            .expect("default gain parameter must be valid");
        tree.add_parameter(1, "bypass", 0.0, 1.0, 0.0)
            .expect("default bypass parameter must be valid");
        tree
    }

    #[inline]
    fn read_lookup(&self) -> LookupGuard<'_> {
        // Dekker ordering: increment `active_readers` (`SeqCst`) BEFORE
        // loading `self.lookup` (`SeqCst`). Writers swap `self.lookup`
        // (`SeqCst`) BEFORE checking `active_readers == 0` (`SeqCst`) to
        // reclaim retired tables, so the loaded table cannot be freed while
        // this guard is live.
        self.active_readers.fetch_add(1, Ordering::SeqCst);
        let ptr = self.lookup.load(Ordering::SeqCst);
        // SAFETY: `ptr` was allocated via `Box::into_raw` and cannot be
        // reclaimed while `active_readers > 0` after the `SeqCst` increment.
        let lookup = unsafe { &*ptr };
        LookupGuard { tree: self, lookup }
    }

    fn publish_and_reclaim(&self, writer: &mut ParamTreeWriter, next_lookup: *mut ParamLookup) {
        let prev_lookup = self.lookup.swap(next_lookup, Ordering::SeqCst);
        writer.retired.push(prev_lookup);
        if self.active_readers.load(Ordering::SeqCst) == 0 {
            for retired in writer.retired.drain(..) {
                // SAFETY: `self.lookup.swap(..., SeqCst)` published the newer
                // table before `active_readers.load(SeqCst) == 0`, and every
                // reader increments `active_readers` (`SeqCst`) before loading
                // `self.lookup` and decrements (`Release`) after finishing.
                // Therefore no reader can reference any retired table.
                unsafe {
                    drop(Box::from_raw(retired));
                }
            }
        }
    }

    /// Register a parameter. Fails on duplicate ids and invalid ranges.
    ///
    /// Each registration swaps in a fresh lookup table and immediately
    /// reclaims retired tables once no real-time reader is in flight,
    /// keeping retained memory O(N) instead of O(N^2).
    pub fn add_parameter(
        &self,
        id: u32,
        name: impl Into<String>,
        min_value: f32,
        max_value: f32,
        default_value: f32,
    ) -> Result<(), AuParamError> {
        let param = Arc::new(AuParameter::new(
            id,
            name,
            min_value,
            max_value,
            default_value,
        )?);
        let mut writer = self.writer.lock();
        let next_lookup = {
            // SAFETY: `self.writer` serializes all mutations to `self.lookup`,
            // so the currently published table stays live until we swap it.
            let current = unsafe { &*self.lookup.load(Ordering::Relaxed) };
            if current.find(id).is_some() {
                return Err(AuParamError::DuplicateParameter(id));
            }
            Box::into_raw(Box::new(current.inserted(&param)))
        };
        writer.in_order.push(param);
        self.publish_and_reclaim(&mut writer, next_lookup);
        self.change_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Register a batch of parameters in one atomic lookup-table swap.
    ///
    /// Validates every parameter (range and uniqueness against both existing
    /// parameters and earlier entries in the batch) before mutating the tree,
    /// so failures leave the tree unchanged.
    pub fn add_parameters<I, S>(&self, params: I) -> Result<(), AuParamError>
    where
        I: IntoIterator<Item = (u32, S, f32, f32, f32)>,
        S: Into<String>,
    {
        let mut built = Vec::new();
        for (id, name, min_value, max_value, default_value) in params {
            built.push(Arc::new(AuParameter::new(
                id,
                name,
                min_value,
                max_value,
                default_value,
            )?));
        }
        if built.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer.lock();
        let next_lookup = {
            // SAFETY: `self.writer` serializes all mutations to `self.lookup`.
            let current = unsafe { &*self.lookup.load(Ordering::Relaxed) };
            let mut batch_ids = std::collections::HashSet::with_capacity(built.len());
            for param in &built {
                let id = param.id();
                if current.find(id).is_some() || !batch_ids.insert(id) {
                    return Err(AuParamError::DuplicateParameter(id));
                }
            }
            Box::into_raw(Box::new(current.inserted_batch(&built)))
        };
        writer.in_order.extend(built);
        self.publish_and_reclaim(&mut writer, next_lookup);
        self.change_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    #[cfg(test)]
    fn retired_table_count(&self) -> usize {
        self.writer.lock().retired.len()
    }

    /// Lock-free monotonic generation counter incremented whenever a parameter
    /// is added or its value changes.
    #[must_use]
    pub fn change_generation(&self) -> u64 {
        self.change_generation.load(Ordering::Acquire)
    }

    /// Number of registered parameters.
    pub fn parameter_count(&self) -> usize {
        self.read_lookup().sorted_by_id.len()
    }

    /// Current value of a parameter, or `None` for an unknown id (lock-free).
    pub fn get_value(&self, id: u32) -> Option<f32> {
        self.read_lookup().find(id).map(AuParameter::get)
    }

    /// Store a clamped value (wait-free, zero locks, zero heap allocations,
    /// and zero inline observer calls even when observers are registered).
    ///
    /// When observers are active, marks the parameter dirty atomically and
    /// enqueues its id into the bounded wait-free observer ring (latching
    /// `observer_overflow` if full or contended) for UI-thread draining via
    /// [`poll_observers`](Self::poll_observers).
    /// Returns the stored value, or [`AuParamError::UnknownParameter`].
    pub fn set_value(&self, id: u32, value: f32) -> Result<f32, AuParamError> {
        let guard = self.read_lookup();
        let param = guard.find(id).ok_or(AuParamError::UnknownParameter(id))?;
        let (stored, changed) = param.set_with_changed(value);
        if !value.is_finite() {
            return Ok(stored);
        }
        if changed {
            self.change_generation.fetch_add(1, Ordering::Release);
        }
        if self.observer_count.load(Ordering::Acquire) > 0
            && !param.observer_dirty.swap(true, Ordering::AcqRel)
            && !self.observer_ring.try_push(id)
        {
            self.observer_overflow.store(true, Ordering::Release);
        }
        Ok(stored)
    }

    /// Whether any dirty parameter updates are pending observer delivery.
    #[must_use]
    pub fn has_pending_observers(&self) -> bool {
        self.observer_overflow.load(Ordering::Acquire) || self.observer_ring.has_pending()
    }

    /// Drain pending dirty parameters and invoke registered observers on the
    /// UI/polling thread.
    ///
    /// Reads each dirty parameter's latest atomic value (`Ordering::Acquire`)
    /// and invokes snapshotted observer closures without holding
    /// `self.observers`. Returns the number of dirty parameter updates
    /// dispatched to registered observers.
    pub fn poll_observers(&self) -> usize {
        if self.observer_count.load(Ordering::Acquire) == 0 {
            for _ in 0..OBSERVER_RING_CAPACITY {
                let Some(id) = self.observer_ring.try_pop() else {
                    break;
                };
                let guard = self.read_lookup();
                if let Some(param) = guard.find(id) {
                    param.observer_dirty.store(false, Ordering::Release);
                }
            }
            if self.observer_overflow.swap(false, Ordering::AcqRel) {
                let guard = self.read_lookup();
                for param in &guard.sorted_by_id {
                    param.observer_dirty.store(false, Ordering::Release);
                }
            }
            return 0;
        }

        let mut dirty_ids: SmallVec<[u32; 32]> = SmallVec::new();
        for _ in 0..OBSERVER_RING_CAPACITY {
            let Some(id) = self.observer_ring.try_pop() else {
                break;
            };
            dirty_ids.push(id);
        }
        let overflowed = self.observer_overflow.swap(false, Ordering::AcqRel);

        let mut notified = 0usize;
        for id in dirty_ids {
            let value = {
                let guard = self.read_lookup();
                let Some(param) = guard.find(id) else {
                    continue;
                };
                if !param.observer_dirty.swap(false, Ordering::AcqRel) {
                    continue;
                }
                param.get()
            };
            if self.notify_observers(id, value) {
                notified += 1;
            }
        }

        if overflowed {
            let overflow_updates: Vec<(u32, f32)> = {
                let guard = self.read_lookup();
                guard
                    .sorted_by_id
                    .iter()
                    .filter(|param| param.observer_dirty.swap(false, Ordering::AcqRel))
                    .map(|param| (param.id(), param.get()))
                    .collect()
            };
            for (id, value) in overflow_updates {
                if self.notify_observers(id, value) {
                    notified += 1;
                }
            }
        }

        notified
    }

    fn notify_observers(&self, id: u32, value: f32) -> bool {
        let callbacks: SmallVec<[AuParamObserver; 4]> = {
            let observers = self.observers.lock();
            if observers.is_empty() {
                return false;
            }
            observers
                .iter()
                .map(|(_, observer)| Arc::clone(observer))
                .collect()
        };
        for observer in callbacks {
            observer(id, value);
        }
        true
    }

    /// Register an observer; returns a token for [`AuParameterTree::remove_observer`].
    pub fn observe(&self, observer: impl Fn(u32, f32) + Send + Sync + 'static) -> u64 {
        let token = self.next_observer.fetch_add(1, Ordering::Relaxed);
        let mut observers = self.observers.lock();
        observers.push((token, Arc::new(observer)));
        self.observer_count
            .store(observers.len(), Ordering::Release);
        token
    }

    /// Remove an observer by token. Returns false for an unknown token.
    pub fn remove_observer(&self, token: u64) -> bool {
        let mut observers = self.observers.lock();
        let before = observers.len();
        observers.retain(|(candidate, _)| *candidate != token);
        let after = observers.len();
        self.observer_count.store(after, Ordering::Release);
        after != before
    }

    /// Current `(id, value)` pairs in registration order.
    pub fn snapshot(&self) -> Vec<(u32, f32)> {
        self.writer
            .lock()
            .in_order
            .iter()
            .map(|param| (param.id(), param.get()))
            .collect()
    }

    /// Serialize the current snapshot (`fullState` analogue).
    pub fn capture_state(&self) -> Vec<u8> {
        AuFullState::encode(&self.snapshot())
    }

    /// Decode `bytes` and apply every entry whose id is registered.
    /// Unknown ids are ignored (forward compatibility); values are clamped.
    /// Returns the number of applied entries.
    pub fn restore_state(&self, bytes: &[u8]) -> Result<usize, AuStateError> {
        let entries = AuFullState::decode(bytes)?;
        let mut applied = 0;
        for (id, value) in entries {
            if self.set_value(id, value).is_ok() {
                applied += 1;
            }
        }
        Ok(applied)
    }
}

/// Versioned byte encoding of a parameter snapshot (`fullState` analogue).
///
/// Layout (all little-endian): magic `u32`, version `u32`, count `u32`,
/// then `count` × (`id u32`, `value f32`).
pub struct AuFullState;

impl AuFullState {
    /// Encode entries to bytes.
    pub fn encode(entries: &[(u32, f32)]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + entries.len() * 8);
        out.extend_from_slice(&AU_STATE_MAGIC.to_le_bytes());
        out.extend_from_slice(&AU_STATE_VERSION.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (id, value) in entries {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// Decode bytes, strictly validating magic, version, and length.
    pub fn decode(bytes: &[u8]) -> Result<Vec<(u32, f32)>, AuStateError> {
        fn word(bytes: &[u8], at: &mut usize) -> Result<[u8; 4], AuStateError> {
            let end = at.checked_add(4).ok_or(AuStateError::Truncated {
                needed: usize::MAX,
                available: bytes.len(),
            })?;
            let word: [u8; 4] = bytes
                .get(*at..end)
                .and_then(|slice| slice.try_into().ok())
                .ok_or(AuStateError::Truncated {
                    needed: end,
                    available: bytes.len(),
                })?;
            *at = end;
            Ok(word)
        }

        if bytes.is_empty() {
            return Err(AuStateError::Empty);
        }
        let mut at = 0;
        let magic = u32::from_le_bytes(word(bytes, &mut at)?);
        if magic != AU_STATE_MAGIC {
            return Err(AuStateError::BadMagic {
                expected: AU_STATE_MAGIC,
                found: magic,
            });
        }
        let version = u32::from_le_bytes(word(bytes, &mut at)?);
        if version != AU_STATE_VERSION {
            return Err(AuStateError::UnsupportedVersion { version });
        }
        let count = u32::from_le_bytes(word(bytes, &mut at)?);
        if count > AU_STATE_MAX_ENTRIES {
            return Err(AuStateError::TooManyEntries { count });
        }
        let mut entries = Vec::with_capacity(count.min(256) as usize);
        for _ in 0..count {
            let id = u32::from_le_bytes(word(bytes, &mut at)?);
            let value = f32::from_le_bytes(word(bytes, &mut at)?);
            entries.push((id, value));
        }
        if at != bytes.len() {
            return Err(AuStateError::TrailingBytes {
                expected: at,
                actual: bytes.len(),
            });
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn default_plugin_params_cover_gain_and_bypass() {
        let tree = AuParameterTree::with_default_plugin_params();
        assert_eq!(tree.parameter_count(), 2);
        assert_eq!(tree.get_value(0), Some(0.8));
        assert_eq!(tree.get_value(1), Some(0.0));
        assert_eq!(tree.get_value(999), None);
    }

    #[test]
    fn duplicate_and_invalid_parameters_are_rejected() {
        let tree = AuParameterTree::new();
        tree.add_parameter(7, "cutoff", 20.0, 20000.0, 440.0)
            .expect("valid parameter registers");
        assert_eq!(
            tree.add_parameter(7, "dup", 0.0, 1.0, 0.5),
            Err(AuParamError::DuplicateParameter(7))
        );
        assert_eq!(
            tree.add_parameter(8, "inverted", 1.0, 0.0, 0.5),
            Err(AuParamError::InvalidRange { id: 8 })
        );
        assert_eq!(
            tree.add_parameter(9, "nan-min", f32::NAN, 1.0, 0.5),
            Err(AuParamError::InvalidRange { id: 9 })
        );
        assert_eq!(tree.parameter_count(), 1);
    }

    #[test]
    fn many_parameters_register_and_resolve_in_order() {
        // 1000 parameters in scrambled id order: incremental table
        // insertion must keep dense and sparse lookups correct and
        // snapshot order equal to registration order.
        let tree = AuParameterTree::new();
        let ids: Vec<u32> = (0..1000u32).map(|i| (i * 613) % 1000).collect();
        for &id in &ids {
            tree.add_parameter(id, format!("p{id}"), 0.0, 1.0, 0.25)
                .expect("unique ids register");
        }
        assert_eq!(tree.parameter_count(), 1000);
        for &id in &ids {
            assert_eq!(tree.get_value(id), Some(0.25), "id {id}");
        }
        assert_eq!(tree.get_value(1000), None);
        let snapshot_ids: Vec<u32> = tree.snapshot().into_iter().map(|(id, _)| id).collect();
        assert_eq!(snapshot_ids, ids);
        assert_eq!(
            tree.add_parameter(ids[500], "dup", 0.0, 1.0, 0.5),
            Err(AuParamError::DuplicateParameter(ids[500]))
        );
    }

    #[test]
    fn values_clamp_and_reject_non_finite_input() {
        let tree = AuParameterTree::new();
        tree.add_parameter(3, "mix", 0.0, 1.0, 0.5)
            .expect("valid parameter registers");
        assert_eq!(tree.set_value(3, 2.0), Ok(1.0));
        assert_eq!(tree.set_value(3, -1.0), Ok(0.0));
        // NaN/+inf keep the current value instead of poisoning the mix.
        assert_eq!(tree.set_value(3, f32::NAN), Ok(0.0));
        assert_eq!(tree.set_value(3, f32::INFINITY), Ok(0.0));
        assert_eq!(tree.get_value(3), Some(0.0));
        assert_eq!(
            tree.set_value(404, 0.5),
            Err(AuParamError::UnknownParameter(404))
        );
    }

    #[test]
    fn non_finite_set_does_not_bump_generation_or_fire_observers() {
        let tree = AuParameterTree::new();
        tree.add_parameter(3, "mix", 0.0, 1.0, 0.5)
            .expect("valid parameter registers");
        let calls = Arc::new(AtomicUsize::new(0));
        let capture = Arc::clone(&calls);
        tree.observe(move |_, _| {
            capture.fetch_add(1, Ordering::Relaxed);
        });
        let gen_before = tree.change_generation();
        assert_eq!(tree.set_value(3, f32::NAN), Ok(0.5));
        assert_eq!(tree.set_value(3, f32::INFINITY), Ok(0.5));
        assert_eq!(tree.set_value(3, f32::NEG_INFINITY), Ok(0.5));
        assert_eq!(tree.change_generation(), gen_before);
        assert!(!tree.has_pending_observers());
        assert_eq!(tree.poll_observers(), 0);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert_eq!(tree.get_value(3), Some(0.5));
    }

    #[test]
    fn normalized_mapping_round_trips() {
        let param = AuParameter::new(1, "pan", -1.0, 1.0, 0.0).expect("valid");
        assert_eq!(param.set_normalized(0.75), 0.5);
        assert!((param.normalized() - 0.75).abs() < 1e-6);
        let degenerate = AuParameter::new(2, "fixed", 0.5, 0.5, 0.5).expect("valid");
        assert_eq!(degenerate.normalized(), 0.0);
        assert_eq!(degenerate.set_normalized(1.0), 0.5);
    }

    #[test]
    fn observers_fire_on_poll_and_unsubscribe_by_token() {
        let tree = AuParameterTree::new();
        tree.add_parameter(5, "level", 0.0, 1.0, 0.0)
            .expect("valid parameter registers");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let capture = Arc::clone(&seen);
        let token = tree.observe(move |id, value| {
            capture.lock().push((id, value));
        });
        tree.set_value(5, 0.25).expect("known id");
        // Audio-thread set_value must NOT invoke observers inline.
        assert!(seen.lock().is_empty());
        assert!(tree.has_pending_observers());
        assert_eq!(tree.poll_observers(), 1);
        assert!(!tree.has_pending_observers());
        assert_eq!(*seen.lock(), vec![(5, 0.25)]);
        assert!(tree.remove_observer(token));
        assert!(!tree.remove_observer(token));
        tree.set_value(5, 0.5).expect("known id");
        assert_eq!(tree.poll_observers(), 0);
        assert_eq!(*seen.lock(), vec![(5, 0.25)]);
    }

    #[test]
    fn state_encode_decode_round_trips() {
        let entries = vec![(0u32, 0.8f32), (1, 0.0), (42, -3.25)];
        let bytes = AuFullState::encode(&entries);
        assert_eq!(AuFullState::decode(&bytes), Ok(entries));
        AuFullState::decode(&[]).unwrap_err();
    }

    #[test]
    fn state_decode_rejects_corrupt_payloads() {
        let bytes = AuFullState::encode(&[(0u32, 0.5f32)]);
        let mut bad_magic = bytes.clone();
        bad_magic[0] ^= 0xff;
        assert!(matches!(
            AuFullState::decode(&bad_magic),
            Err(AuStateError::BadMagic { .. })
        ));
        let mut bad_version = bytes.clone();
        bad_version[4] = 0x7f;
        assert!(matches!(
            AuFullState::decode(&bad_version),
            Err(AuStateError::UnsupportedVersion { .. })
        ));
        assert!(matches!(
            AuFullState::decode(&bytes[..bytes.len() - 1]),
            Err(AuStateError::Truncated { .. })
        ));
        assert!(matches!(AuFullState::decode(&[]), Err(AuStateError::Empty)));
        let mut too_many = AuFullState::encode(&[]);
        too_many[8..12].copy_from_slice(&(AU_STATE_MAX_ENTRIES + 1).to_le_bytes());
        assert!(matches!(
            AuFullState::decode(&too_many),
            Err(AuStateError::TooManyEntries { .. })
        ));
        let mut with_trailing = bytes.clone();
        with_trailing.push(0xAA);
        assert_eq!(
            AuFullState::decode(&with_trailing),
            Err(AuStateError::TrailingBytes {
                expected: bytes.len(),
                actual: bytes.len() + 1,
            })
        );
    }

    #[test]
    fn tree_state_restore_applies_known_ids_and_ignores_unknown() {
        let tree = AuParameterTree::with_default_plugin_params();
        tree.set_value(0, 0.1).expect("known id");
        let bytes = AuFullState::encode(&[(0u32, 0.9f32), (777u32, 0.5f32)]);
        assert_eq!(tree.restore_state(&bytes), Ok(1));
        assert_eq!(tree.get_value(0), Some(0.9));
        assert_eq!(tree.capture_state(), tree.capture_state());
        // A captured snapshot restores exactly.
        tree.set_value(0, 0.1).expect("known id");
        let snapshot = tree.capture_state();
        assert_eq!(tree.restore_state(&snapshot), Ok(2));
        assert_eq!(tree.get_value(0), Some(0.1));
    }

    #[test]
    fn reentrant_observer_can_remove_itself_and_register_without_deadlock() {
        let tree = Arc::new(AuParameterTree::with_default_plugin_params());
        tree.add_parameter(1000, "sparse", 0.0, 10.0, 5.0)
            .expect("sparse id > 256 registers");
        assert_eq!(tree.get_value(1000), Some(5.0));

        let token_cell = Arc::new(Mutex::new(0u64));
        let followup_calls = Arc::new(AtomicUsize::new(0));
        let tree_for_cb = Arc::clone(&tree);
        let token_for_cb = Arc::clone(&token_cell);
        let followup_for_cb = Arc::clone(&followup_calls);

        let token = tree.observe(move |_id, _val| {
            let tok = *token_for_cb.lock();
            assert!(tree_for_cb.remove_observer(tok));
            let c = Arc::clone(&followup_for_cb);
            tree_for_cb.observe(move |_, _| {
                c.fetch_add(1, Ordering::Relaxed);
            });
        });
        *token_cell.lock() = token;

        assert_eq!(tree.set_value(1000, 7.5), Ok(7.5));
        assert_eq!(followup_calls.load(Ordering::Relaxed), 0);
        assert_eq!(tree.poll_observers(), 1);
        assert_eq!(followup_calls.load(Ordering::Relaxed), 0);
        assert_eq!(tree.set_value(1000, 2.5), Ok(2.5));
        assert_eq!(tree.poll_observers(), 1);
        assert_eq!(followup_calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn add_parameter_reclaims_retired_tables_instead_of_retaining_quadratic_history() {
        let tree = AuParameterTree::new();
        for id in 0..1000u32 {
            tree.add_parameter(id, format!("p{id}"), 0.0, 1.0, 0.5)
                .expect("unique id registers");
        }
        assert_eq!(tree.parameter_count(), 1000);
        assert_eq!(
            tree.retired_table_count(),
            0,
            "retired lookup tables must be reclaimed once idle instead of growing O(N^2)"
        );
    }

    #[test]
    fn add_parameters_batch_registers_atomically_and_rejects_duplicates() {
        let tree = AuParameterTree::new();
        tree.add_parameters([
            (10, "ten", 0.0, 1.0, 0.25),
            (300, "sparse", -1.0, 1.0, 0.5),
            (2, "two", 0.0, 10.0, 5.0),
        ])
        .expect("batch registers");
        assert_eq!(tree.parameter_count(), 3);
        assert_eq!(tree.get_value(10), Some(0.25));
        assert_eq!(tree.get_value(300), Some(0.5));
        assert_eq!(tree.get_value(2), Some(5.0));
        assert_eq!(tree.retired_table_count(), 0);

        // Duplicate inside batch leaves tree untouched.
        assert_eq!(
            tree.add_parameters([
                (50, "fifty", 0.0, 1.0, 0.0),
                (50, "fifty-dup", 0.0, 1.0, 0.0),
            ]),
            Err(AuParamError::DuplicateParameter(50))
        );
        assert_eq!(tree.get_value(50), None);
        assert_eq!(tree.parameter_count(), 3);
    }

    #[test]
    fn concurrent_readers_stay_safe_while_writer_swaps_and_reclaims_tables() {
        use std::sync::atomic::AtomicBool;
        let tree = Arc::new(AuParameterTree::with_default_plugin_params());
        let done = Arc::new(AtomicBool::new(false));
        let mut readers = Vec::new();
        for _ in 0..4 {
            let tree = Arc::clone(&tree);
            let done = Arc::clone(&done);
            readers.push(std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    assert!(tree.get_value(0).is_some());
                    let _ = tree.get_value(500);
                }
            }));
        }
        for id in 2..600u32 {
            tree.add_parameter(id, format!("p{id}"), 0.0, 1.0, 0.5)
                .expect("unique id");
        }
        done.store(true, Ordering::Relaxed);
        for reader in readers {
            reader.join().expect("reader thread should finish cleanly");
        }
        // One final registration after readers finish drains any table that
        // happened to retire while a reader was mid-lookup.
        tree.add_parameter(600, "p600", 0.0, 1.0, 0.5)
            .expect("final id");
        assert_eq!(tree.retired_table_count(), 0);
    }

    #[test]
    fn set_value_never_invokes_observers_inline_and_coalesces_bursts_to_latest() {
        let tree = AuParameterTree::new();
        tree.add_parameter(0, "gain", 0.0, 1.0, 0.0)
            .expect("valid id");
        let observed = Arc::new(Mutex::new(Vec::new()));
        let capture = Arc::clone(&observed);
        tree.observe(move |id, value| {
            capture.lock().push((id, value));
        });

        // Rapid burst on one parameter coalesces into one dirty slot holding
        // the latest Release-stored value.
        for step in 1..=20 {
            let v = (step as f32) * 0.05;
            tree.set_value(0, v).expect("known id");
        }
        assert!(
            observed.lock().is_empty(),
            "setter thread must never run observers"
        );
        assert!(tree.has_pending_observers());
        assert_eq!(tree.poll_observers(), 1);
        assert!(!tree.has_pending_observers());
        assert_eq!(*observed.lock(), vec![(0, 1.0)]);
        assert_eq!(tree.poll_observers(), 0);
    }

    #[test]
    fn observer_ring_overflow_drains_all_dirty_parameters_losslessly() {
        let tree = AuParameterTree::new();
        let total = 320u32;
        tree.add_parameters((0..total).map(|id| (id, format!("p{id}"), 0.0, 1000.0, 0.0)))
            .expect("batch registers");

        let seen = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let capture = Arc::clone(&seen);
        tree.observe(move |id, value| {
            capture.lock().insert(id, value);
        });

        for id in 0..total {
            tree.set_value(id, id as f32 + 1.0).expect("known id");
        }
        assert!(tree.has_pending_observers());
        let drained = tree.poll_observers();
        assert_eq!(drained, total as usize);
        assert!(!tree.has_pending_observers());
        let map = seen.lock();
        assert_eq!(map.len(), total as usize);
        for id in 0..total {
            assert_eq!(map.get(&id).copied(), Some(id as f32 + 1.0));
        }
    }

    #[test]
    fn concurrent_audio_set_value_never_blocks_and_ui_poll_converges() {
        let tree = Arc::new(AuParameterTree::new());
        tree.add_parameters((0..16u32).map(|id| (id, format!("p{id}"), 0.0, 10_000.0, 0.0)))
            .expect("batch registers");

        let observed = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let capture = Arc::clone(&observed);
        let setter_tid = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ui_tid = std::thread::current().id();
        tree.observe(move |id, value| {
            assert_eq!(
                std::thread::current().id(),
                ui_tid,
                "observers must only execute on the UI polling thread"
            );
            capture.lock().insert(id, value);
        });

        let stop = Arc::new(AtomicBool::new(false));
        let mut writers = Vec::new();
        for worker in 0..4u32 {
            let tree = Arc::clone(&tree);
            let stop = Arc::clone(&stop);
            let tids = Arc::clone(&setter_tid);
            writers.push(std::thread::spawn(move || {
                tids.lock().unwrap().push(std::thread::current().id());
                for iter in 1..=1000u32 {
                    let id = (worker * 4) + (iter % 4);
                    tree.set_value(id, iter as f32).expect("known id");
                }
                while !stop.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
            }));
        }

        // Poll from UI thread while writers run, then once more after writers finish.
        for _ in 0..20 {
            let _ = tree.poll_observers();
            std::thread::yield_now();
        }
        stop.store(true, Ordering::Release);
        for writer in writers {
            writer.join().expect("writer thread");
        }
        while tree.has_pending_observers() {
            let _ = tree.poll_observers();
        }

        let map = observed.lock();
        for id in 0..16u32 {
            assert_eq!(map.get(&id).copied(), tree.get_value(id));
        }
    }
}
