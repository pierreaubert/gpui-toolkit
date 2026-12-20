use hashbrown::{DefaultHashBuilder, HashTable};
/// Text measurement abstraction and caching, ported from chenglou/pretext.
///
/// Instead of the browser's canvas `measureText()`, users provide a [`TextMeasure`]
/// implementation backed by their text rendering system (e.g., GPUI, CoreText, etc.).
use std::cell::{Cell, RefCell};
use std::hash::BuildHasher;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

use crate::analysis::is_cjk;

thread_local! {
    /// Reusable grapheme byte-range scratch for breaking segments into
    /// user-perceived characters. Storing offsets rather than `&str` slices
    /// avoids lifetime issues with the thread-local buffer.
    static GRAPHEME_SCRATCH: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
    /// Reusable f64 buffer for per-grapheme and prefix widths.
    static WIDTH_SCRATCH: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    /// Reusable measurement cache shared across `prepare()` calls on the same thread.
    static PREPARE_MEASURE_CACHE: RefCell<Option<MeasureCache>> = const { RefCell::new(None) };
    static SCRATCH_REVISION: Cell<u64> = const { Cell::new(0) };
}

/// Maximum bytes retained by each of the two per-thread metric scratch buffers.
pub const MAX_RETAINED_METRIC_SCRATCH_BYTES: usize = 64 * 1024;

/// Returns reusable metric scratch bytes retained on the calling thread.
///
/// In-progress measurements own their working buffers outside thread-local state.
pub fn retained_measurement_scratch_bytes() -> usize {
    GRAPHEME_SCRATCH
        .with_borrow(|scratch| std::mem::size_of::<(usize, usize)>() * scratch.capacity())
        + WIDTH_SCRATCH.with_borrow(|scratch| std::mem::size_of::<f64>() * scratch.capacity())
}

/// Releases reusable metric scratch storage on the calling thread.
///
/// In-progress measurements discard their buffers on return after this request.
pub fn trim_measurement_scratch() {
    SCRATCH_REVISION.set(SCRATCH_REVISION.get().wrapping_add(1));
    GRAPHEME_SCRATCH.with_borrow_mut(|scratch| *scratch = Vec::new());
    WIDTH_SCRATCH.with_borrow_mut(|scratch| *scratch = Vec::new());
    PREPARE_MEASURE_CACHE.with_borrow_mut(|cache| *cache = None);
}

/// Runs `operation` with a reusable thread-local [`MeasureCache`].
///
/// Takes the cache out of TLS across the callback so nested/re-entrant
/// preparation cannot borrow-conflict and panics never poison TLS.
pub(crate) fn with_prepare_measure_cache<R>(
    measure: &dyn TextMeasure,
    operation: impl FnOnce(&mut MeasureCache) -> R,
) -> R {
    let revision = SCRATCH_REVISION.get();
    let mut cache = PREPARE_MEASURE_CACHE
        .with_borrow_mut(Option::take)
        .unwrap_or_default();
    let result = operation(&mut cache);
    if !measure.cache_key_is_stable() {
        // Discard unkeyed entries so Arc<str> keys aren't retained across
        // calls, while keeping hash-table and slot capacities warm.
        cache.clear();
    }
    if revision == SCRATCH_REVISION.get() {
        PREPARE_MEASURE_CACHE.with_borrow_mut(|retained| {
            if retained.is_none() {
                *retained = Some(cache);
            }
        });
    }
    result
}

fn with_scratch<T: 'static, R>(
    key: &'static std::thread::LocalKey<RefCell<Vec<T>>>,
    operation: impl FnOnce(&mut Vec<T>) -> R,
) -> R {
    let revision = SCRATCH_REVISION.get();
    // No TLS borrow spans the measurer callback: nested preparation can rent
    // another buffer, and panics drop local scratch rather than poisoning TLS.
    let mut scratch = key.with_borrow_mut(std::mem::take);
    let result = operation(&mut scratch);
    scratch.clear();
    if revision == SCRATCH_REVISION.get()
        && scratch.capacity() <= MAX_RETAINED_METRIC_SCRATCH_BYTES / std::mem::size_of::<T>().max(1)
    {
        key.with_borrow_mut(|retained| {
            if retained.capacity() < scratch.capacity() {
                *retained = scratch;
            }
        });
    }
    result
}

// ---------------------------------------------------------------------------
// TextMeasure trait
// ---------------------------------------------------------------------------

/// Trait for measuring text advance widths.
///
/// Implement this backed by your text rendering system. The implementation
/// should be configured with a specific font before being passed to `prepare()`.
pub trait TextMeasure {
    /// Measure the advance width (in pixels/points) of the given text string.
    fn measure_width(&self, text: &str) -> f64;

    /// Stable identity and revision token for retained measurement caches.
    ///
    /// Implementations whose metrics change in place should override this and
    /// change the token whenever font, scale, locale, or shaping state changes.
    /// Semantic keys must identify all metric-affecting settings, including the
    /// backend. The default address is valid only inside a [`MeasureCache::scope`].
    fn cache_key(&self) -> u64 {
        (std::ptr::from_ref::<Self>(self).cast::<()>() as usize) as u64
    }

    /// Whether [`Self::cache_key`] identifies this measure across independent
    /// layout solves.
    ///
    /// The default key is the object's address, which is only safe during one
    /// solve: a later measure can be allocated at the same address with
    /// different metrics. Implementations that return a semantic identity from
    /// [`Self::cache_key`] must override this to return `true`; the identity
    /// must change whenever their font, scale, locale, or shaping state does.
    fn cache_key_is_stable(&self) -> bool {
        false
    }

    /// Shape a run, returning per-grapheme advances plus cluster mapping.
    ///
    /// Backends with a real shaper (`HarfBuzz`, rustybuzz, CoreText) override
    /// this to return glyph advances with ligature/kerning applied; the
    /// default returns `None`, and [`shape_run`] falls back to measuring each
    /// grapheme with [`TextMeasure::measure_width`]. Overriding this never
    /// changes [`PrepareOptions`](crate::PrepareOptions): callers keep passing
    /// the same options and `shape_run` picks the richer path automatically.
    fn shape_run(&self, _text: &str) -> Option<ShapedRun> {
        None
    }
}

// ---------------------------------------------------------------------------
// Engine profile
// ---------------------------------------------------------------------------

/// Engine-specific tuning parameters. In the original JS library these were
/// auto-detected per browser; in Rust you configure them explicitly.
#[derive(Debug, Clone, Copy)]
pub struct EngineProfile {
    /// Epsilon for float comparison when fitting text into a line width.
    /// Safari uses `1/64`, Chromium uses `0.005`.
    pub line_fit_epsilon: f64,
    /// Whether to carry CJK characters after closing quotes into the next segment.
    /// Chromium-specific behavior.
    pub carry_cjk_after_closing_quote: bool,
    /// Whether to prefer prefix-width accumulation for breakable runs.
    /// Safari-specific behavior.
    pub prefer_prefix_widths_for_breakable_runs: bool,
    /// Whether to prefer breaking at soft hyphens earlier.
    /// Safari-specific behavior.
    pub prefer_early_soft_hyphen_break: bool,
}

impl Default for EngineProfile {
    fn default() -> Self {
        Self {
            line_fit_epsilon: 0.005,
            carry_cjk_after_closing_quote: false,
            prefer_prefix_widths_for_breakable_runs: false,
            prefer_early_soft_hyphen_break: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Shaping seam
// ---------------------------------------------------------------------------

/// One shaped cluster: the advance width of a user-perceived character plus
/// the byte range it covers in the source run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    /// Advance width in pixels/points.
    pub advance: f64,
    /// Byte offset of the cluster start within the shaped run.
    pub cluster_start: u32,
    /// Byte offset of the cluster end within the shaped run.
    pub cluster_end: u32,
}

/// Shaped form of a text run: per-grapheme advances with cluster mapping.
///
/// This is the seam where a real shaper (HarfBuzz/rustybuzz) plugs in without
/// changing `PrepareOptions` or the prepare/layout split: [`shape_run`]
/// prefers [`TextMeasure::shape_run`] when a backend provides it and otherwise
/// derives advances from [`TextMeasure::measure_width`].
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedRun {
    /// One entry per grapheme in the run, in order.
    pub glyphs: Arc<[ShapedGlyph]>,
    /// Total advance (sum of `glyphs` advances).
    pub width: f64,
}

impl ShapedRun {
    /// Advances only, in grapheme order.
    pub fn advances(&self) -> Vec<f64> {
        self.glyphs.iter().map(|g| g.advance).collect()
    }
}

/// Shape `text` into per-grapheme advances.
///
/// Uses [`TextMeasure::shape_run`] when the backend provides shaping;
/// otherwise measures each grapheme with [`TextMeasure::measure_width`]
/// (no ligatures/kerning). Always returns one [`ShapedGlyph`] per grapheme.
pub fn shape_run(text: &str, measure: &dyn TextMeasure) -> ShapedRun {
    if let Some(shaped) = measure.shape_run(text) {
        return shaped;
    }
    let mut glyphs = Vec::new();
    let mut width = 0.0;
    for (start, g) in text.grapheme_indices(true) {
        let advance = measure.measure_width(g);
        width += advance;
        glyphs.push(ShapedGlyph {
            advance,
            cluster_start: start as u32,
            cluster_end: (start + g.len()) as u32,
        });
    }
    ShapedRun {
        glyphs: Arc::from(glyphs.into_boxed_slice()),
        width,
    }
}

// ---------------------------------------------------------------------------
// Segment metrics
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SegmentMetrics {
    pub width: f64,
    pub contains_cjk: bool,
    pub grapheme_widths: Option<Arc<[f64]>>,
    pub grapheme_prefix_widths: Option<Arc<[f64]>>,
}

// ---------------------------------------------------------------------------
// Measurement cache
// ---------------------------------------------------------------------------

/// Retained cache memory and activity under its conservative accounting model.
///
/// Map storage uses its reported allocation size; queue storage uses its capacity.
/// Allocator bookkeeping and caller-owned returned metrics are outside this model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeasureCacheStats {
    /// Number of retained segment entries.
    pub entries: usize,
    /// Shared key and grapheme-array allocation bytes, including Arc headers.
    pub payload_bytes: usize,
    /// Charged map and recency-queue capacity bytes.
    pub container_bytes: usize,
    /// Sum of payload and container charges.
    pub retained_bytes: usize,
    /// Largest retained charge after any completed cache operation.
    pub high_water_bytes: usize,
    /// Existing base or derived metric accesses.
    pub hits: u64,
    /// Base metric calculations.
    pub misses: u64,
    /// Admissions rejected or removed to satisfy memory/entry limits.
    pub evictions: u64,
}

const NONE_SLOT: u32 = u32::MAX;
const ASCII_CACHE_START: u8 = 0x20;
const ASCII_CACHE_LEN: usize = 96; // 0x20..=0x7F

enum CacheSlot {
    Occupied {
        key: Arc<str>,
        metrics: SegmentMetrics,
        prev: u32,
        next: u32,
        referenced: bool,
    },
    Vacant {
        next_free: u32,
    },
}

/// Caches segment metrics with bounded retained storage and clock eviction.
///
/// Hits mark a second-chance bit in O(1). Admission walks an intrusive
/// doubly-linked clock ring over pre-allocated slots in O(1), clearing
/// second-chance bits before evicting an entry without shrinking containers
/// on eviction. Byte limits include keys, grapheme arrays, Arc headers and
/// conservative container-capacity charges. Returned metric snapshots belong
/// to callers and can outlive cache eviction.
///
/// Raw lookups retain measurements only when [`TextMeasure::cache_key_is_stable`]
/// is true. Use [`Self::scope`] for repeated lookups with an unkeyed provider;
/// the session borrows one provider and cannot accidentally switch instances.
pub struct MeasureCache {
    index: HashTable<u32>,
    hash_builder: DefaultHashBuilder,
    slots: Vec<CacheSlot>,
    head: u32,
    tail: u32,
    free_head: u32,
    ascii_widths: [f64; ASCII_CACHE_LEN],
    capacity: usize,
    max_bytes: usize,
    payload_bytes: usize,
    measurement_key: Option<(bool, u64)>,
    /// Construction-time provider identity (`bound_to`); `None` is the
    /// legacy unbound cache that follows whichever provider it sees.
    bound_key: Option<(bool, u64)>,
    /// Whether the provider selected by the latest lookup may read and
    /// write retained entries. Foreign providers on a bound cache are
    /// measured fresh and retain nothing.
    retain_current: bool,
    high_water_bytes: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
}

/// Default maximum retained measurement entries.
pub const DEFAULT_MEASURE_CACHE_CAPACITY: usize = 4096;
/// Default retained-memory charge budget (4 MiB).
pub const DEFAULT_MEASURE_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

#[inline]
fn hash_str(hash_builder: &DefaultHashBuilder, s: &str) -> u64 {
    hash_builder.hash_one(s)
}

fn metric_payload_bytes(seg_bytes: usize, metrics: &SegmentMetrics) -> usize {
    let arc_header = 2 * std::mem::size_of::<usize>() + std::mem::align_of::<usize>() - 1;
    let mut bytes = seg_bytes.saturating_add(arc_header);
    for widths in [&metrics.grapheme_widths, &metrics.grapheme_prefix_widths]
        .into_iter()
        .flatten()
    {
        bytes = bytes
            .saturating_add(arc_header)
            .saturating_add(std::mem::size_of_val(widths.as_ref()));
    }
    bytes
}

impl MeasureCache {
    pub fn new() -> Self {
        Self::with_budgets(
            DEFAULT_MEASURE_CACHE_CAPACITY,
            DEFAULT_MEASURE_CACHE_MAX_BYTES,
        )
    }

    /// Limits entry count without imposing a byte budget.
    ///
    /// Retention memory still scales with `capacity` times the largest
    /// measured segment; prefer [`Self::with_budgets`] unless the caller
    /// provides its own byte accounting. (A dedicated `unbounded()`
    /// constructor used to exist and was removed: unbounded retention
    /// in a long-lived editor is a leak, and the budget pair makes the
    /// choice explicit.)
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_budgets(capacity, usize::MAX)
    }

    /// Limits entry count and conservative retained-memory charges.
    ///
    /// A zero entry/byte limit disables retention. Oversized results are returned
    /// without being retained. This does not limit the measurer's own transient
    /// work, result arrays retained by callers, or allocator bookkeeping.
    /// Hash-table growth working memory can temporarily exceed the limit.
    pub fn with_budgets(capacity: usize, max_bytes: usize) -> Self {
        Self {
            index: HashTable::new(),
            hash_builder: DefaultHashBuilder::default(),
            slots: Vec::new(),
            head: NONE_SLOT,
            tail: NONE_SLOT,
            free_head: NONE_SLOT,
            ascii_widths: [f64::NAN; ASCII_CACHE_LEN],
            capacity,
            max_bytes,
            payload_bytes: 0,
            measurement_key: None,
            bound_key: None,
            retain_current: true,
            high_water_bytes: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Creates a cache bound at construction to one provider identity.
    ///
    /// The bound identity is the provider's current
    /// `(cache_key_is_stable, cache_key)` pair. Lookups with any other
    /// provider are measured fresh every time, retain nothing, and do
    /// not evict the bound provider's entries — a stale or foreign
    /// metric can never be served from retention. Because the key also
    /// carries the revision, a provider that bumps its key after a
    /// font/scale/locale change must be re-bound with [`Self::rebind`]
    /// (which clears retained metrics).
    pub fn bound_to(measure: &dyn TextMeasure) -> Self {
        Self::bound_to_with_budgets(
            measure,
            DEFAULT_MEASURE_CACHE_CAPACITY,
            DEFAULT_MEASURE_CACHE_MAX_BYTES,
        )
    }

    /// [`Self::bound_to`] with explicit entry/byte budgets.
    pub fn bound_to_with_budgets(
        measure: &dyn TextMeasure,
        capacity: usize,
        max_bytes: usize,
    ) -> Self {
        let mut cache = Self::with_budgets(capacity, max_bytes);
        cache.rebind(measure);
        cache
    }

    /// Rebinds this cache to `measure`'s current identity, clearing
    /// retained metrics. Use after a provider revision (`cache_key`)
    /// change on a bound cache.
    pub fn rebind(&mut self, measure: &dyn TextMeasure) {
        self.clear();
        self.bound_key = Some((measure.cache_key_is_stable(), measure.cache_key()));
        self.measurement_key = self.bound_key;
        self.retain_current = true;
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Reports retained charges and cumulative cache activity.
    pub fn stats(&self) -> MeasureCacheStats {
        let container_bytes = self.container_bytes();
        MeasureCacheStats {
            entries: self.index.len(),
            payload_bytes: self.payload_bytes,
            container_bytes,
            retained_bytes: self.payload_bytes.saturating_add(container_bytes),
            high_water_bytes: self.high_water_bytes,
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
        }
    }

    /// Discards metrics while preserving reusable container capacity and counters.
    pub fn clear(&mut self) {
        self.index.clear();
        self.slots.clear();
        self.head = NONE_SLOT;
        self.tail = NONE_SLOT;
        self.free_head = NONE_SLOT;
        self.ascii_widths.fill(f64::NAN);
        self.payload_bytes = 0;
        self.measurement_key = None;
    }

    /// Releases all cache-owned allocations, preserving cumulative counters.
    pub fn trim(&mut self) {
        self.clear();
        self.index = HashTable::new();
        self.slots = Vec::new();
    }

    /// Borrows one measurement provider for a series of cached lookups.
    ///
    /// Unkeyed providers start a fresh cache session. Stable semantic keys may
    /// reuse metrics across sessions; changing the key invalidates all metrics.
    /// Metrics must remain unchanged within a session unless `cache_key` changes.
    ///
    /// # Examples
    ///
    /// ```
    /// use gpui_pretext::{MeasureCache, TextMeasure};
    /// struct Monospace;
    /// impl TextMeasure for Monospace {
    ///     fn measure_width(&self, text: &str) -> f64 {
    ///         text.chars().count() as f64 * 8.0
    ///     }
    /// }
    /// let mut cache = MeasureCache::new();
    /// let measure = Monospace;
    /// let mut session = cache.scope(&measure);
    /// assert_eq!(session.get_width("hello"), 40.0);
    /// assert_eq!(session.get_width("hello"), 40.0); // Cached.
    /// ```
    pub fn scope<'a>(&'a mut self, measure: &'a dyn TextMeasure) -> MeasurementSession<'a> {
        self.select_measure(measure, false);
        MeasurementSession {
            cache: self,
            measure,
        }
    }

    fn select_measure(&mut self, measure: &dyn TextMeasure, scoped: bool) {
        let key = (measure.cache_key_is_stable(), measure.cache_key());
        if self.bound_key.is_some_and(|bound| bound != key) {
            // Foreign provider on a bound cache: fresh measurements
            // only, bound entries untouched.
            self.retain_current = false;
            return;
        }
        self.retain_current = true;
        if (!key.0 && !scoped) || self.measurement_key != Some(key) {
            self.clear();
            self.measurement_key = Some(key);
        }
    }

    fn container_bytes(&self) -> usize {
        self.index.allocation_size().saturating_add(
            self.slots
                .capacity()
                .saturating_mul(std::mem::size_of::<CacheSlot>()),
        )
    }

    #[inline]
    fn retained_bytes(&self) -> usize {
        self.payload_bytes.saturating_add(self.container_bytes())
    }

    #[inline]
    fn find_slot(&self, seg: &str) -> Option<u32> {
        let hash = hash_str(&self.hash_builder, seg);
        self.index
            .find(hash, |&slot_idx| {
                matches!(
                    &self.slots[slot_idx as usize],
                    CacheSlot::Occupied { key, .. } if key.as_ref() == seg
                )
            })
            .copied()
    }

    #[inline]
    fn link_tail(&mut self, idx: u32) {
        let old_tail = self.tail;
        if let CacheSlot::Occupied { prev, next, .. } = &mut self.slots[idx as usize] {
            *prev = old_tail;
            *next = NONE_SLOT;
        }
        if old_tail == NONE_SLOT {
            self.head = idx;
        } else if let CacheSlot::Occupied { next, .. } = &mut self.slots[old_tail as usize] {
            *next = idx;
        }
        self.tail = idx;
    }

    #[inline]
    fn unlink(&mut self, idx: u32) {
        let (prev_idx, next_idx) = match &self.slots[idx as usize] {
            CacheSlot::Occupied { prev, next, .. } => (*prev, *next),
            CacheSlot::Vacant { .. } => return,
        };
        if prev_idx == NONE_SLOT {
            self.head = next_idx;
        } else if let CacheSlot::Occupied { next, .. } = &mut self.slots[prev_idx as usize] {
            *next = next_idx;
        }
        if next_idx == NONE_SLOT {
            self.tail = prev_idx;
        } else if let CacheSlot::Occupied { prev, .. } = &mut self.slots[next_idx as usize] {
            *prev = prev_idx;
        }
        if let CacheSlot::Occupied { prev, next, .. } = &mut self.slots[idx as usize] {
            *prev = NONE_SLOT;
            *next = NONE_SLOT;
        }
    }

    fn alloc_slot(&mut self, key: Arc<str>, metrics: SegmentMetrics) -> Option<u32> {
        let slot = CacheSlot::Occupied {
            key,
            metrics,
            prev: NONE_SLOT,
            next: NONE_SLOT,
            referenced: false,
        };
        if self.free_head != NONE_SLOT {
            let idx = self.free_head;
            let next_free = match &self.slots[idx as usize] {
                CacheSlot::Vacant { next_free } => *next_free,
                CacheSlot::Occupied { .. } => NONE_SLOT,
            };
            self.free_head = next_free;
            self.slots[idx as usize] = slot;
            return Some(idx);
        }
        let idx = u32::try_from(self.slots.len()).ok()?;
        if idx == NONE_SLOT {
            return None;
        }
        if self.slots.capacity() == 0 && self.capacity < 4 {
            self.slots.reserve_exact(self.capacity.max(1));
        }
        self.slots.push(slot);
        Some(idx)
    }

    fn evict_one(&mut self) -> bool {
        while self.head != NONE_SLOT {
            let idx = self.head;
            let referenced = match &mut self.slots[idx as usize] {
                CacheSlot::Occupied { referenced, .. } => {
                    let was_ref = *referenced;
                    if was_ref {
                        *referenced = false;
                    }
                    was_ref
                }
                CacheSlot::Vacant { .. } => {
                    self.head = NONE_SLOT;
                    self.tail = NONE_SLOT;
                    return false;
                }
            };
            if referenced {
                self.unlink(idx);
                self.link_tail(idx);
                continue;
            }
            self.unlink(idx);
            let evicted = std::mem::replace(
                &mut self.slots[idx as usize],
                CacheSlot::Vacant {
                    next_free: self.free_head,
                },
            );
            self.free_head = idx;
            if let CacheSlot::Occupied { key, metrics, .. } = evicted {
                let hash = hash_str(&self.hash_builder, &key);
                if let Ok(entry) = self.index.find_entry(hash, |&slot_idx| slot_idx == idx) {
                    entry.remove();
                }
                self.payload_bytes = self
                    .payload_bytes
                    .saturating_sub(metric_payload_bytes(key.len(), &metrics));
                self.evictions = self.evictions.saturating_add(1);
                return true;
            }
        }
        false
    }

    fn enforce_budget(&mut self) {
        while self.index.len() > self.capacity || self.retained_bytes() > self.max_bytes {
            if self.index.is_empty() {
                self.index = HashTable::new();
                self.slots = Vec::new();
                self.head = NONE_SLOT;
                self.tail = NONE_SLOT;
                self.free_head = NONE_SLOT;
                break;
            }
            if !self.evict_one() {
                break;
            }
        }
        self.high_water_bytes = self.high_water_bytes.max(self.retained_bytes());
    }

    fn store(&mut self, seg: &str, metrics: &SegmentMetrics) {
        if !self.retain_current {
            return;
        }
        let bytes = metric_payload_bytes(seg.len(), metrics);

        if let Some(idx) = self.find_slot(seg) {
            let old_bytes = match &self.slots[idx as usize] {
                CacheSlot::Occupied { key, metrics, .. } => {
                    metric_payload_bytes(key.len(), metrics)
                }
                CacheSlot::Vacant { .. } => 0,
            };
            self.payload_bytes = self.payload_bytes.saturating_sub(old_bytes);
            if self.capacity == 0 || bytes > self.max_bytes {
                self.unlink(idx);
                let evicted = std::mem::replace(
                    &mut self.slots[idx as usize],
                    CacheSlot::Vacant {
                        next_free: self.free_head,
                    },
                );
                self.free_head = idx;
                if let CacheSlot::Occupied { key, .. } = evicted {
                    let hash = hash_str(&self.hash_builder, &key);
                    if let Ok(entry) = self.index.find_entry(hash, |&slot_idx| slot_idx == idx) {
                        entry.remove();
                    }
                }
                self.evictions = self.evictions.saturating_add(1);
                self.enforce_budget();
                return;
            }
            // Unlink while making room so evict_one cannot evict the slot being updated.
            self.unlink(idx);
            while self.head != NONE_SLOT
                && self
                    .payload_bytes
                    .saturating_add(bytes)
                    .saturating_add(self.container_bytes())
                    > self.max_bytes
            {
                if !self.evict_one() {
                    break;
                }
            }
            if let CacheSlot::Occupied {
                metrics: slot_metrics,
                referenced,
                ..
            } = &mut self.slots[idx as usize]
            {
                *slot_metrics = metrics.clone();
                *referenced = false;
            }
            self.payload_bytes = self.payload_bytes.saturating_add(bytes);
            self.link_tail(idx);
            self.enforce_budget();
            return;
        }

        if self.capacity == 0 || bytes > self.max_bytes {
            self.evictions = self.evictions.saturating_add(1);
            self.enforce_budget();
            return;
        }

        // Prevent container growth from blowing the byte budget when we can
        // evict and reuse an existing slot/bucket in O(1) instead.
        if !self.index.is_empty() && self.free_head == NONE_SLOT && self.slots.len() == self.slots.capacity() {
            let next_slots_cap = self.slots.capacity().saturating_mul(2).max(4);
            let projected_slots_bytes =
                next_slots_cap.saturating_mul(std::mem::size_of::<CacheSlot>());
            let projected_container = self
                .index
                .allocation_size()
                .saturating_add(projected_slots_bytes);
            if self
                .payload_bytes
                .saturating_add(bytes)
                .saturating_add(projected_container)
                > self.max_bytes
            {
                self.evict_one();
            }
        }
        if !self.index.is_empty() && self.index.len() == self.index.capacity() {
            let projected_index_bytes = self.index.allocation_size().saturating_mul(2).max(64);
            let projected_container = projected_index_bytes.saturating_add(
                self.slots
                    .capacity()
                    .saturating_mul(std::mem::size_of::<CacheSlot>()),
            );
            if self
                .payload_bytes
                .saturating_add(bytes)
                .saturating_add(projected_container)
                > self.max_bytes
            {
                self.evict_one();
            }
        }

        while !self.index.is_empty()
            && (self.index.len() >= self.capacity
                || self
                    .payload_bytes
                    .saturating_add(bytes)
                    .saturating_add(self.container_bytes())
                    > self.max_bytes)
        {
            if !self.evict_one() {
                break;
            }
        }

        let key: Arc<str> = Arc::from(seg);
        let Some(idx) = self.alloc_slot(key, metrics.clone()) else {
            self.evictions = self.evictions.saturating_add(1);
            return;
        };
        let hash = hash_str(&self.hash_builder, seg);
        let hash_builder = &self.hash_builder;
        let slots = &self.slots;
        self.index
            .insert_unique(hash, idx, |&existing_idx| match &slots[existing_idx as usize] {
                CacheSlot::Occupied { key, .. } => hash_str(hash_builder, key),
                CacheSlot::Vacant { .. } => 0,
            });
        self.payload_bytes = self.payload_bytes.saturating_add(bytes);
        self.link_tail(idx);
        self.enforce_budget();
    }

    #[inline]
    fn ascii_char_width(&mut self, byte: u8, slice: &str, measure: &dyn TextMeasure) -> f64 {
        if self.retain_current
            && self.capacity > 0
            && self.max_bytes > 0
            && byte >= ASCII_CACHE_START
        {
            let idx = usize::from(byte - ASCII_CACHE_START);
            let cached = self.ascii_widths[idx];
            if !cached.is_nan() {
                return cached;
            }
            let w = measure.measure_width(slice);
            if !w.is_nan() {
                self.ascii_widths[idx] = w;
            }
            w
        } else {
            measure.measure_width(slice)
        }
    }

    /// Returns an owned metrics snapshot; oversized snapshots are not retained.
    pub fn get_segment_metrics(&mut self, seg: &str, measure: &dyn TextMeasure) -> SegmentMetrics {
        self.select_measure(measure, false);
        self.segment_metrics(seg, measure)
    }

    fn segment_metrics(&mut self, seg: &str, measure: &dyn TextMeasure) -> SegmentMetrics {
        if self.retain_current
            && let Some(idx) = self.find_slot(seg)
            && let CacheSlot::Occupied {
                metrics,
                referenced,
                ..
            } = &mut self.slots[idx as usize]
        {
            *referenced = true;
            self.hits = self.hits.saturating_add(1);
            return metrics.clone();
        }
        self.measure_segment(seg, measure)
    }

    fn measure_segment(&mut self, seg: &str, measure: &dyn TextMeasure) -> SegmentMetrics {
        self.misses = self.misses.saturating_add(1);
        let metrics = SegmentMetrics {
            width: measure.measure_width(seg),
            contains_cjk: !seg.is_ascii() && is_cjk(seg),
            grapheme_widths: None,
            grapheme_prefix_widths: None,
        };
        self.store(seg, &metrics);
        metrics
    }

    pub fn get_width(&mut self, seg: &str, measure: &dyn TextMeasure) -> f64 {
        self.select_measure(measure, false);
        self.width(seg, measure)
    }

    fn width(&mut self, seg: &str, measure: &dyn TextMeasure) -> f64 {
        if self.retain_current
            && let Some(idx) = self.find_slot(seg)
            && let CacheSlot::Occupied {
                metrics,
                referenced,
                ..
            } = &mut self.slots[idx as usize]
        {
            *referenced = true;
            self.hits = self.hits.saturating_add(1);
            return metrics.width;
        }
        self.measure_segment(seg, measure).width
    }

    /// Returns grapheme advances, or `None` for fewer than two graphemes.
    pub fn get_grapheme_widths(
        &mut self,
        seg: &str,
        measure: &dyn TextMeasure,
    ) -> Option<Arc<[f64]>> {
        self.select_measure(measure, false);
        self.grapheme_widths(seg, measure)
    }

    fn grapheme_widths(&mut self, seg: &str, measure: &dyn TextMeasure) -> Option<Arc<[f64]>> {
        if self.retain_current
            && let Some(idx) = self.find_slot(seg)
            && let CacheSlot::Occupied {
                metrics,
                referenced,
                ..
            } = &mut self.slots[idx as usize]
            && let Some(widths) = &metrics.grapheme_widths
        {
            *referenced = true;
            self.hits = self.hits.saturating_add(1);
            return (!widths.is_empty()).then(|| widths.clone());
        }
        let mut metrics = self.segment_metrics(seg, measure);
        let widths: Arc<[f64]> = if seg.is_ascii() && !seg.contains('\r') {
            if seg.len() <= 1 {
                Arc::from([])
            } else {
                with_scratch(&WIDTH_SCRATCH, |widths| {
                    widths.reserve(seg.len());
                    for (i, &b) in seg.as_bytes().iter().enumerate() {
                        widths.push(self.ascii_char_width(b, &seg[i..=i], measure));
                    }
                    Arc::from(widths.as_slice())
                })
            }
        } else {
            with_scratch(&GRAPHEME_SCRATCH, |graphemes| {
                graphemes.extend(
                    seg.grapheme_indices(true)
                        .map(|(start, g)| (start, start + g.len())),
                );
                with_scratch(&WIDTH_SCRATCH, |widths| {
                    if graphemes.len() > 1 {
                        widths.reserve(graphemes.len());
                        for &(start, end) in graphemes.iter() {
                            let slice = &seg[start..end];
                            let w = if slice.len() == 1 {
                                self.ascii_char_width(slice.as_bytes()[0], slice, measure)
                            } else {
                                measure.measure_width(slice)
                            };
                            widths.push(w);
                        }
                    }
                    Arc::from(widths.as_slice())
                })
            })
        };
        metrics.grapheme_widths = Some(widths.clone());
        self.store(seg, &metrics);
        (!widths.is_empty()).then_some(widths)
    }

    /// Returns cumulative advances, or `None` for fewer than two graphemes.
    pub fn get_grapheme_prefix_widths(
        &mut self,
        seg: &str,
        measure: &dyn TextMeasure,
    ) -> Option<Arc<[f64]>> {
        self.select_measure(measure, false);
        self.grapheme_prefix_widths(seg, measure)
    }

    fn grapheme_prefix_widths(
        &mut self,
        seg: &str,
        measure: &dyn TextMeasure,
    ) -> Option<Arc<[f64]>> {
        if self.retain_current
            && let Some(idx) = self.find_slot(seg)
            && let CacheSlot::Occupied {
                metrics,
                referenced,
                ..
            } = &mut self.slots[idx as usize]
            && let Some(widths) = &metrics.grapheme_prefix_widths
        {
            *referenced = true;
            self.hits = self.hits.saturating_add(1);
            return (!widths.is_empty()).then(|| widths.clone());
        }
        let widths = self.grapheme_widths(seg, measure);
        let prefix: Arc<[f64]> = with_scratch(&WIDTH_SCRATCH, |scratch| {
            if let Some(widths) = &widths {
                scratch.extend_from_slice(widths);
            }
            let mut running = 0.0;
            for width in scratch.iter_mut() {
                running += *width;
                *width = running;
            }
            Arc::from(scratch.as_slice())
        });
        let mut metrics = self.segment_metrics(seg, measure);
        // When the grapheme payload was oversized, it was returned to this call
        // without remaining in the map. Its ownership still belongs to the result.
        metrics.grapheme_widths = Some(widths.unwrap_or_else(|| Arc::from([])));
        metrics.grapheme_prefix_widths = Some(prefix.clone());
        self.store(seg, &metrics);
        (!prefix.is_empty()).then_some(prefix)
    }

    #[cfg(test)]
    fn contains_key(&self, seg: &str) -> bool {
        self.find_slot(seg).is_some()
    }
}

/// Cached measurements tied to one borrowed provider.
///
/// Created by [`MeasureCache::scope`]. A new unkeyed session cannot reuse a
/// previous provider's address, even when stack slots are recycled.
pub struct MeasurementSession<'a> {
    cache: &'a mut MeasureCache,
    measure: &'a dyn TextMeasure,
}

impl MeasurementSession<'_> {
    /// Returns segment metrics for this session's measurement provider.
    pub fn get_segment_metrics(&mut self, seg: &str) -> SegmentMetrics {
        self.cache.select_measure(self.measure, true);
        self.cache.segment_metrics(seg, self.measure)
    }

    /// Returns advance width for this session's measurement provider.
    pub fn get_width(&mut self, seg: &str) -> f64 {
        self.cache.select_measure(self.measure, true);
        self.cache.width(seg, self.measure)
    }

    /// Returns per-grapheme advances, or `None` for a single grapheme.
    pub fn get_grapheme_widths(&mut self, seg: &str) -> Option<Arc<[f64]>> {
        self.cache.select_measure(self.measure, true);
        self.cache.grapheme_widths(seg, self.measure)
    }

    /// Returns cumulative advances, or `None` for a single grapheme.
    pub fn get_grapheme_prefix_widths(&mut self, seg: &str) -> Option<Arc<[f64]>> {
        self.cache.select_measure(self.measure, true);
        self.cache.grapheme_prefix_widths(seg, self.measure)
    }
}

impl Default for MeasureCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_budget_accounts_for_metric_arrays_and_container_capacity() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::with_budgets(32, 4096);
        cache.get_width("abc", &measure);
        let base = cache.stats();
        assert!(base.container_bytes > 0);
        let widths = cache.get_grapheme_widths("abc", &measure).unwrap();
        let graphemes = cache.stats();
        assert!(
            graphemes.payload_bytes
                >= base.payload_bytes + 3 * 8 + 2 * std::mem::size_of::<usize>()
        );
        let prefix = cache.get_grapheme_prefix_widths("abc", &measure).unwrap();
        assert!(
            cache.stats().payload_bytes
                >= graphemes.payload_bytes + 3 * 8 + 2 * std::mem::size_of::<usize>()
        );
        assert_eq!(
            cache.stats().retained_bytes,
            cache.stats().payload_bytes + cache.stats().container_bytes
        );
        let weak = Arc::downgrade(&widths);
        drop(widths);
        drop(prefix);
        assert!(weak.upgrade().is_some());
        cache.trim();
        assert!(weak.upgrade().is_none());
        assert_eq!(cache.stats().retained_bytes, 0);
        assert!(cache.stats().high_water_bytes > 0);
    }

    #[test]
    fn oversized_and_disabled_entries_return_results_without_retention() {
        let measure = FixedWidthMeasure { char_width: 2.0 };
        let text = "a".repeat(1024);
        let mut cache = MeasureCache::with_budgets(16, 512);
        assert_eq!(cache.get_width(&text, &measure), 2048.0);
        assert!(cache.is_empty());
        assert_eq!(cache.stats().retained_bytes, 0);
        let widths = cache.get_grapheme_widths(&text, &measure).unwrap();
        assert_eq!(widths.len(), 1024);
        assert_eq!(widths[500], 2.0);
        let prefix = cache.get_grapheme_prefix_widths(&text, &measure).unwrap();
        assert_eq!(prefix[1023], 2048.0);
        assert!(cache.is_empty());
        assert_eq!(cache.stats().retained_bytes, 0);
        for (entries, bytes) in [(0, 4096), (16, 0), (1, 64)] {
            let mut disabled = MeasureCache::with_budgets(entries, bytes);
            assert_eq!(disabled.get_width("ab", &measure), 4.0);
            assert_eq!(
                disabled
                    .get_grapheme_prefix_widths("ab", &measure)
                    .unwrap()
                    .as_ref(),
                &[2.0, 4.0]
            );
            assert_eq!(disabled.stats().retained_bytes, 0);
            assert!(disabled.is_empty());
        }
    }

    #[test]
    fn charged_memory_plateaus_during_width_and_metric_churn() {
        let measure = FixedWidthMeasure { char_width: 1.0 };
        let mut cache = MeasureCache::with_budgets(128, 4096);
        for index in 0..1000 {
            let text = format!("{index}-{}", "x".repeat(index % 64));
            cache.get_width(&text, &measure);
            assert!(cache.stats().retained_bytes <= 4096);
            cache.get_grapheme_widths(&text, &measure);
            assert!(cache.stats().retained_bytes <= 4096);
            cache.get_grapheme_prefix_widths(&text, &measure);
            let stats = cache.stats();
            assert!(stats.entries <= 128);
            assert!(stats.retained_bytes <= 4096);
            assert!(stats.high_water_bytes <= 4096);
        }
        assert!(cache.stats().evictions > 0);
        cache.trim();
        assert_eq!(cache.stats().retained_bytes, 0);
    }

    #[test]
    fn scratch_is_bounded_reentrant_and_trimmed_during_active_measurement() {
        struct Reentrant {
            called: Cell<bool>,
            trim: bool,
        }
        impl TextMeasure for Reentrant {
            fn measure_width(&self, text: &str) -> f64 {
                // Trigger during individual-grapheme measurement, when both
                // outer working buffers are active outside their TLS cells.
                if text.len() == 1 && !self.called.replace(true) {
                    let mut nested = MeasureCache::new();
                    let nested_measure = FixedWidthMeasure { char_width: 2.0 };
                    assert_eq!(
                        nested
                            .get_grapheme_prefix_widths("ab", &nested_measure)
                            .unwrap()
                            .as_ref(),
                        &[2.0, 4.0]
                    );
                    if self.trim {
                        trim_measurement_scratch();
                    }
                }
                text.graphemes(true).count() as f64
            }
        }
        trim_measurement_scratch();
        let mut cache = MeasureCache::with_budgets(16, 512);
        let long = "a".repeat(10_000);
        assert_eq!(
            cache
                .get_grapheme_prefix_widths(&long, &FixedWidthMeasure { char_width: 1.0 })
                .unwrap()
                .len(),
            10_000
        );
        assert!(retained_measurement_scratch_bytes() <= 2 * MAX_RETAINED_METRIC_SCRATCH_BYTES);
        for trim in [false, true] {
            let measure = Reentrant {
                called: Cell::new(false),
                trim,
            };
            assert_eq!(
                cache.get_grapheme_widths("abc", &measure).unwrap().as_ref(),
                &[1.0; 3]
            );
            assert!(measure.called.get());
            if trim {
                assert_eq!(retained_measurement_scratch_bytes(), 0);
            }
        }
        trim_measurement_scratch();
        assert_eq!(retained_measurement_scratch_bytes(), 0);
    }

    #[test]
    fn raw_unkeyed_lookups_remeasure_each_provider_and_all_metric_kinds() {
        struct Unkeyed(std::cell::Cell<f64>);
        impl TextMeasure for Unkeyed {
            fn measure_width(&self, text: &str) -> f64 {
                text.graphemes(true).count() as f64 * self.0.get()
            }
        }
        let mut cache = MeasureCache::new();
        assert_eq!(
            cache.get_width("abc", &Unkeyed(std::cell::Cell::new(1.0))),
            3.0
        );
        assert_eq!(
            cache.get_width("abc", &Unkeyed(std::cell::Cell::new(2.0))),
            6.0
        );
        let measure = Unkeyed(std::cell::Cell::new(1.0));
        assert_eq!(
            cache.get_grapheme_widths("ab", &measure).unwrap().as_ref(),
            &[1.0, 1.0]
        );
        measure.0.set(2.0);
        assert_eq!(
            cache.get_grapheme_widths("ab", &measure).unwrap().as_ref(),
            &[2.0, 2.0]
        );
        assert_eq!(
            cache
                .get_grapheme_prefix_widths("ab", &measure)
                .unwrap()
                .as_ref(),
            &[2.0, 4.0]
        );
        measure.0.set(3.0);
        assert_eq!(
            cache
                .get_grapheme_prefix_widths("ab", &measure)
                .unwrap()
                .as_ref(),
            &[3.0, 6.0]
        );
        assert_eq!(cache.get_segment_metrics("ab", &measure).width, 6.0);
    }

    #[test]
    // The bare block scopes the first session borrow; `semicolon_outside_block`
    // and `semicolon_if_nothing_returned` cannot both be satisfied there.
    #[allow(clippy::semicolon_outside_block)]
    fn unkeyed_sessions_cache_within_one_borrow_and_start_fresh_afterwards() {
        struct Counting {
            width: f64,
            calls: std::cell::Cell<usize>,
        }
        impl TextMeasure for Counting {
            fn measure_width(&self, text: &str) -> f64 {
                self.calls.set(self.calls.get() + 1);
                self.width * text.graphemes(true).count() as f64
            }
        }
        let mut measure = Counting {
            width: 1.0,
            calls: std::cell::Cell::new(0),
        };
        let mut storage = MeasureCache::new();
        {
            let mut session = storage.scope(&measure);
            assert_eq!(session.get_width("abc"), 3.0);
            assert_eq!(session.get_width("abc"), 3.0);
            let first = session.get_grapheme_widths("abc").unwrap();
            let second = session.get_grapheme_widths("abc").unwrap();
            assert!(Arc::ptr_eq(&first, &second));
            let first = session.get_grapheme_prefix_widths("abc").unwrap();
            let second = session.get_grapheme_prefix_widths("abc").unwrap();
            assert!(Arc::ptr_eq(&first, &second));
            assert_eq!(measure.calls.get(), 4);
        }
        measure.width = 2.0;
        let mut session = storage.scope(&measure);
        assert_eq!(session.get_width("abc"), 6.0);
        assert_eq!(
            session.get_grapheme_prefix_widths("abc").unwrap().as_ref(),
            &[2.0, 4.0, 6.0]
        );
    }

    #[test]
    fn semantic_identity_and_revision_invalidate_widths_graphemes_and_prefixes() {
        struct Revisioned(std::cell::Cell<u64>);
        impl TextMeasure for Revisioned {
            fn measure_width(&self, text: &str) -> f64 {
                self.0.get() as f64 * text.graphemes(true).count() as f64
            }
            fn cache_key(&self) -> u64 {
                self.0.get()
            }
            fn cache_key_is_stable(&self) -> bool {
                true
            }
        }
        let measure = Revisioned(std::cell::Cell::new(1));
        let mut cache = MeasureCache::new();
        let first = cache.get_grapheme_prefix_widths("ab", &measure).unwrap();
        let same_metrics = Revisioned(std::cell::Cell::new(1));
        assert!(Arc::ptr_eq(
            &first,
            &cache
                .get_grapheme_prefix_widths("ab", &same_metrics)
                .unwrap()
        ));
        measure.0.set(2);
        assert_eq!(cache.get_segment_metrics("ab", &measure).width, 4.0);
        assert_eq!(
            cache.get_grapheme_widths("ab", &measure).unwrap().as_ref(),
            &[2.0, 2.0]
        );
        assert_eq!(
            cache
                .get_grapheme_prefix_widths("ab", &measure)
                .unwrap()
                .as_ref(),
            &[2.0, 4.0]
        );
        let mut session = cache.scope(&measure);
        measure.0.set(3);
        assert_eq!(session.get_width("ab"), 6.0);
        assert_eq!(
            session.get_grapheme_prefix_widths("ab").unwrap().as_ref(),
            &[3.0, 6.0]
        );
    }

    #[test]
    fn bound_cache_serves_foreign_providers_fresh_and_keeps_bound_entries() {
        struct Keyed {
            key: u64,
            width: f64,
            calls: std::cell::Cell<usize>,
        }
        impl Keyed {
            fn new(key: u64, width: f64) -> Self {
                Self {
                    key,
                    width,
                    calls: std::cell::Cell::new(0),
                }
            }
        }
        impl TextMeasure for Keyed {
            fn measure_width(&self, text: &str) -> f64 {
                self.calls.set(self.calls.get() + 1);
                self.width * text.graphemes(true).count() as f64
            }
            fn cache_key(&self) -> u64 {
                self.key
            }
            fn cache_key_is_stable(&self) -> bool {
                true
            }
        }
        let bound = Keyed::new(1, 2.0);
        let foreign = Keyed::new(2, 5.0);
        let mut cache = MeasureCache::bound_to(&bound);
        assert_eq!(cache.get_width("ab", &bound), 4.0);
        assert_eq!(cache.get_width("ab", &bound), 4.0);
        assert_eq!(bound.calls.get(), 1, "bound provider hits retention");
        // Foreign provider: fresh metrics, nothing retained or evicted.
        assert_eq!(cache.get_width("ab", &foreign), 10.0);
        assert_eq!(cache.get_width("ab", &foreign), 10.0);
        assert_eq!(foreign.calls.get(), 2, "foreign provider never caches");
        assert_eq!(
            cache.get_grapheme_widths("ab", &foreign).unwrap().as_ref(),
            &[5.0, 5.0]
        );
        assert_eq!(cache.len(), 1, "only the bound entry is retained");
        // Bound entries survive foreign lookups untouched.
        let hits = cache.stats().hits;
        assert_eq!(cache.get_width("ab", &bound), 4.0);
        assert_eq!(cache.stats().hits, hits + 1);
        assert_eq!(bound.calls.get(), 1);
        // Rebind adopts the new identity and clears.
        cache.rebind(&foreign);
        assert!(cache.is_empty());
        assert_eq!(cache.get_width("ab", &foreign), 10.0);
        assert_eq!(cache.get_width("ab", &foreign), 10.0);
        assert_eq!(foreign.calls.get(), 6, "one new retained measurement");
    }

    struct FixedWidthMeasure {
        char_width: f64,
    }

    impl TextMeasure for FixedWidthMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * self.char_width
        }

        fn cache_key(&self) -> u64 {
            self.char_width.to_bits()
        }
        fn cache_key_is_stable(&self) -> bool {
            true
        }
    }

    #[test]
    fn test_measure_cache() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();

        assert!((cache.get_width("hello", &measure) - 50.0).abs() < 0.001);
        // Second call should use cache
        assert!((cache.get_width("hello", &measure) - 50.0).abs() < 0.001);
    }

    #[test]
    fn test_grapheme_widths() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();

        // Ensure metrics exist first
        let _ = cache.get_width("abc", &measure);
        let widths = cache.get_grapheme_widths("abc", &measure);
        assert!(widths.is_some());
        let widths = widths.unwrap();
        assert_eq!(widths.len(), 3);
    }

    #[test]
    fn test_grapheme_widths_without_pre_populate() {
        // Issue 4: get_grapheme_widths should work even if parent entry doesn't exist yet
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();

        // Call get_grapheme_widths directly without calling get_width first
        let widths = cache.get_grapheme_widths("xyz", &measure);
        assert!(widths.is_some());
        assert_eq!(widths.as_ref().unwrap().len(), 3);

        // Second call should use cache (not re-measure) and return the same Arc allocation.
        let widths2 = cache.get_grapheme_widths("xyz", &measure);
        assert_eq!(widths, widths2);
        assert!(std::ptr::eq(
            widths.as_ref().unwrap().as_ptr(),
            widths2.as_ref().unwrap().as_ptr()
        ));
    }

    #[test]
    fn test_grapheme_widths_single_grapheme_returns_none() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();
        assert!(cache.get_grapheme_widths("x", &measure).is_none());
    }

    #[test]
    fn test_grapheme_prefix_widths_without_pre_populate() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();

        let widths = cache.get_grapheme_prefix_widths("abc", &measure);
        assert!(widths.is_some());
        let widths = widths.unwrap();
        assert_eq!(widths.len(), 3);
        // Prefix widths should be cumulative: 10, 20, 30
        assert!((widths[0] - 10.0).abs() < 0.001);
        assert!((widths[1] - 20.0).abs() < 0.001);
        assert!((widths[2] - 30.0).abs() < 0.001);
    }

    #[test]
    fn test_grapheme_prefix_widths_cache_identity() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();

        let first = cache.get_grapheme_prefix_widths("abc", &measure);
        let second = cache.get_grapheme_prefix_widths("abc", &measure);
        assert!(std::ptr::eq(
            first.as_ref().unwrap().as_ptr(),
            second.as_ref().unwrap().as_ptr()
        ));
    }

    #[test]
    fn test_grapheme_widths_sentinel_cache_hit() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();
        assert!(cache.get_grapheme_widths("x", &measure).is_none());
        // Second call should hit the cached sentinel and return None.
        assert!(cache.get_grapheme_widths("x", &measure).is_none());
    }

    #[test]
    fn test_grapheme_prefix_widths_sentinel_cache_hit() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::new();
        assert!(cache.get_grapheme_prefix_widths("x", &measure).is_none());
        // Second call should hit the cached sentinel and return None.
        assert!(cache.get_grapheme_prefix_widths("x", &measure).is_none());
    }

    #[test]
    fn test_measure_cache_default() {
        let cache = MeasureCache::default();
        assert!(cache.is_empty());
    }

    #[test]
    fn clock_eviction_gives_referenced_entries_a_second_chance() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let mut cache = MeasureCache::with_capacity(2);

        let _ = cache.get_width("aaa", &measure);
        let _ = cache.get_width("bbb", &measure);
        assert_eq!(cache.len(), 2);
        // Reference "aaa" so the clock grants it a second chance.
        let _ = cache.get_width("aaa", &measure);
        let _ = cache.get_width("ccc", &measure);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_key("aaa"));
        assert!(cache.contains_key("ccc"));
        assert!(!cache.contains_key("bbb"));
    }

    #[test]
    fn test_bounded_cache_stays_correct_after_eviction() {
        struct CountingMeasure(std::cell::Cell<usize>);
        impl TextMeasure for CountingMeasure {
            fn measure_width(&self, text: &str) -> f64 {
                self.0.set(self.0.get() + 1);
                text.chars().count() as f64 * 10.0
            }
        }
        let measure = CountingMeasure(std::cell::Cell::new(0));
        let mut cache = MeasureCache::with_capacity(1);
        assert!((cache.get_width("ab", &measure) - 20.0).abs() < 0.001);
        // Evicted by the next insert; re-measure must still be correct.
        assert!((cache.get_width("cd", &measure) - 20.0).abs() < 0.001);
        assert!((cache.get_width("ab", &measure) - 20.0).abs() < 0.001);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn test_shape_run_fallback_measures_graphemes() {
        let measure = FixedWidthMeasure { char_width: 10.0 };
        let shaped = shape_run("abc", &measure);
        assert_eq!(shaped.glyphs.len(), 3);
        assert!((shaped.width - 30.0).abs() < 0.001);
        assert_eq!(
            shaped
                .glyphs
                .iter()
                .map(|g| (g.cluster_start, g.cluster_end))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2), (2, 3)]
        );
    }

    #[test]
    fn test_shape_run_prefers_backend_shaping() {
        struct KernedMeasure;
        impl TextMeasure for KernedMeasure {
            fn measure_width(&self, text: &str) -> f64 {
                text.chars().count() as f64 * 10.0
            }
            fn shape_run(&self, text: &str) -> Option<ShapedRun> {
                // Fake kerned backend: "AV" pairs cost 15 instead of 20.
                let mut glyphs = Vec::new();
                let mut width = 0.0;
                let mut chars = text.chars().peekable();
                let mut byte = 0;
                while let Some(ch) = chars.next() {
                    let len = ch.len_utf8();
                    let mut adv = 10.0;
                    if ch == 'A' && chars.peek() == Some(&'V') {
                        adv = 5.0;
                    }
                    width += adv;
                    glyphs.push(ShapedGlyph {
                        advance: adv,
                        cluster_start: byte as u32,
                        cluster_end: (byte + len) as u32,
                    });
                    byte += len;
                }
                Some(ShapedRun {
                    glyphs: Arc::from(glyphs.into_boxed_slice()),
                    width,
                })
            }
        }
        let measure = KernedMeasure;
        let shaped = shape_run("AV", &measure);
        assert!((shaped.width - 15.0).abs() < 0.001);
        assert_eq!(shaped.glyphs.len(), 2);
    }
}
