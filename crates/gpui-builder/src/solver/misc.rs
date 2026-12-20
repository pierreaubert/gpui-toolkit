use crate::types::Axis;
use gpui_pretext::{
    EngineProfile, PrepareOptions, PreparedText, TextMeasure, layout, prepare,
    prepare_with_segments, walk_line_ranges,
};
use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;

/// Deterministic Second-Chance (Clock) associative map.
///
/// Unlike `HashMap::keys().next()`, eviction order depends strictly on insertion
/// and access history rather than randomized hash seeds: cold unreferenced entries
/// evict in exact FIFO order while recently accessed entries receive a second chance.
#[derive(Debug)]
pub(crate) struct ClockMap<K, V> {
    index: HashMap<K, usize>,
    slots: Vec<Option<ClockSlot<K, V>>>,
    free: Vec<usize>,
    hand: usize,
}

#[derive(Debug)]
struct ClockSlot<K, V> {
    key: K,
    value: V,
    referenced: bool,
}

impl<K, V> Default for ClockMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> ClockMap<K, V> {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
            hand: 0,
        }
    }

    fn len(&self) -> usize {
        self.index.len()
    }

    fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    fn clear(&mut self) {
        self.index.clear();
        self.slots.clear();
        self.free.clear();
        self.hand = 0;
    }

    fn shrink_to_fit(&mut self)
    where
        K: Eq + Hash,
    {
        self.index.shrink_to_fit();
        self.slots.shrink_to_fit();
        self.free.shrink_to_fit();
    }

    fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q> + Eq + Hash,
        Q: Eq + Hash + ?Sized,
    {
        self.index.contains_key(key)
    }

    fn get_touch<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q> + Eq + Hash,
        Q: Eq + Hash + ?Sized,
    {
        let &slot_idx = self.index.get(key)?;
        let slot = self.slots[slot_idx].as_mut()?;
        slot.referenced = true;
        Some(&slot.value)
    }

    fn get_mut_touch<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q> + Eq + Hash,
        Q: Eq + Hash + ?Sized,
    {
        let &slot_idx = self.index.get(key)?;
        let slot = self.slots[slot_idx].as_mut()?;
        slot.referenced = true;
        Some(&mut slot.value)
    }

    fn entry_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V
    where
        K: Clone + Eq + Hash,
    {
        if let Some(&slot_idx) = self.index.get(&key) {
            let slot = self.slots[slot_idx].as_mut().expect("indexed slot present");
            slot.referenced = true;
            return &mut slot.value;
        }
        let value = make();
        let slot_idx = if let Some(idx) = self.free.pop() {
            self.slots[idx] = Some(ClockSlot {
                key: key.clone(),
                value,
                referenced: false,
            });
            idx
        } else {
            let idx = self.slots.len();
            self.slots.push(Some(ClockSlot {
                key: key.clone(),
                value,
                referenced: false,
            }));
            idx
        };
        self.index.insert(key, slot_idx);
        &mut self.slots[slot_idx].as_mut().expect("inserted slot").value
    }

    fn insert(&mut self, key: K, value: V) -> Option<V>
    where
        K: Clone + Eq + Hash,
    {
        if let Some(&slot_idx) = self.index.get(&key) {
            let slot = self.slots[slot_idx].as_mut().expect("indexed slot present");
            slot.referenced = true;
            return Some(std::mem::replace(&mut slot.value, value));
        }
        let slot_idx = if let Some(idx) = self.free.pop() {
            self.slots[idx] = Some(ClockSlot {
                key: key.clone(),
                value,
                referenced: false,
            });
            idx
        } else {
            let idx = self.slots.len();
            self.slots.push(Some(ClockSlot {
                key: key.clone(),
                value,
                referenced: false,
            }));
            idx
        };
        self.index.insert(key, slot_idx);
        None
    }

    /// Evicts one entry using deterministic Clock (Second-Chance FIFO) sweep.
    fn evict_one(&mut self) -> Option<(K, V)>
    where
        K: Eq + Hash,
    {
        if self.index.is_empty() || self.slots.is_empty() {
            return None;
        }
        let n = self.slots.len();
        for _ in 0..=(n * 2) {
            let idx = self.hand % n;
            self.hand = (idx + 1) % n;
            if let Some(slot) = &mut self.slots[idx] {
                if slot.referenced {
                    slot.referenced = false;
                } else {
                    let evicted = self.slots[idx].take().expect("occupied slot");
                    self.index.remove(&evicted.key);
                    if self.index.is_empty() {
                        self.slots.clear();
                        self.free.clear();
                        self.hand = 0;
                    } else {
                        self.free.push(idx);
                    }
                    return Some((evicted.key, evicted.value));
                }
            }
        }
        None
    }

    /// Retain only entries for which `keep` returns `true`, invoking `on_remove`
    /// for each removed `(key, value)` pair.
    fn retain(
        &mut self,
        mut keep: impl FnMut(&K, &V) -> bool,
        mut on_remove: impl FnMut(K, V),
    ) where
        K: Eq + Hash,
    {
        if self.index.is_empty() {
            return;
        }
        for idx in 0..self.slots.len() {
            let remove = self.slots[idx]
                .as_ref()
                .is_some_and(|slot| !keep(&slot.key, &slot.value));
            if remove {
                let evicted = self.slots[idx].take().expect("occupied slot");
                self.index.remove(&evicted.key);
                self.free.push(idx);
                on_remove(evicted.key, evicted.value);
            }
        }
        if self.index.is_empty() {
            self.slots.clear();
            self.free.clear();
            self.hand = 0;
        }
    }

    fn keys(&self) -> impl Iterator<Item = &K> {
        self.slots.iter().flatten().map(|slot| &slot.key)
    }

    #[cfg(test)]
    fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().flatten().map(|slot| &slot.value)
    }
}

fn evict_nested_one<OuterK, InnerK, InnerV>(
    outer: &mut ClockMap<OuterK, ClockMap<InnerK, InnerV>>,
) -> Option<(InnerK, InnerV)>
where
    OuterK: Eq + Hash,
    InnerK: Eq + Hash,
{
    if outer.is_empty() || outer.slots.is_empty() {
        return None;
    }
    let n = outer.slots.len();
    for _ in 0..=(n * 2) {
        let idx = outer.hand % n;
        outer.hand = (idx + 1) % n;
        let Some(slot) = &mut outer.slots[idx] else {
            continue;
        };
        if slot.referenced {
            slot.referenced = false;
            continue;
        }
        let evicted = slot.value.evict_one();
        if slot.value.is_empty() {
            let empty_outer = outer.slots[idx].take().expect("occupied outer slot");
            outer.index.remove(&empty_outer.key);
            outer.free.push(idx);
        }
        if evicted.is_some() {
            return evicted;
        }
    }
    None
}

/// Persistent cache for `Sizing::Text` measurements and their underlying
/// [`PreparedText`] data.
///
/// The cache survives across `solve` calls, so repeated layouts of the same
/// text (same content, measure, profile and options) avoid re-running text
/// analysis and measurement.
///
/// The cache is meant to be shared via [`Rc`]`<`[`RefCell`]`<`[`TextMeasureCache`]`>>`
/// and passed into [`solve_with_cache`](crate::solver::solve_with_cache) /
/// [`solve_tree_with_cache`](crate::solver::solve_tree_with_cache). For a cache
/// retained across calls, [`TextMeasure::cache_key`](gpui_pretext::TextMeasure::cache_key)
/// must be a semantic identity that changes when metrics do; the pointer-based
/// trait default is suitable only for a single solve call.
/// Retained-byte and activity counters for [`TextMeasureCache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextMeasureCacheStats {
    /// Charged retained bytes (estimated; see `prepared_charge`).
    pub retained_bytes: usize,
    /// Peak charged retained bytes since creation.
    pub high_water_bytes: usize,
    /// Entries dropped by capacity/byte eviction.
    pub evictions: u64,
}

/// Prepared vertical text paired with lightweight line-count memoization so
/// resizing across widths that do not change wrapping avoids both cache-key
/// thrashing and redundant line-breaking passes.
#[derive(Debug)]
struct CachedVerticalText {
    prepared: PreparedText,
    /// Minimum possible line count for this text (at `max_width = f64::MAX`).
    min_lines: usize,
    /// Smallest finite `cross_size` observed that achieved `min_lines`, or
    /// `f64::INFINITY` if not yet observed. Any finite `cross_size >= min_lines_width`
    /// is guaranteed to fit in `min_lines` lines without re-running `layout`.
    min_lines_width: f64,
    /// Most recently queried `cross_size` bits (for fast exact-width repeats).
    last_cross_bits: u32,
    /// Line count at `last_cross_bits`.
    last_line_count: usize,
    /// Whether `last_cross_bits` has been populated.
    has_last: bool,
}

impl CachedVerticalText {
    fn new(prepared: PreparedText, profile: &EngineProfile) -> Self {
        let min_lines = layout(&prepared, f64::MAX, 1.0, profile).line_count;
        Self {
            prepared,
            min_lines,
            min_lines_width: if min_lines == 0 { 0.0 } else { f64::INFINITY },
            last_cross_bits: 0,
            last_line_count: min_lines,
            has_last: false,
        }
    }

    fn height(&mut self, cross_size: f32, line_height: f32, profile: &EngineProfile) -> f32 {
        let cross_bits = cross_size.to_bits();
        if self.has_last && !cross_size.is_nan() && cross_bits == self.last_cross_bits {
            return (self.last_line_count as f64 * f64::from(line_height)) as f32;
        }
        let cross = f64::from(cross_size);
        let line_count = if cross.is_finite() && cross >= self.min_lines_width {
            self.min_lines
        } else {
            let line_count = layout(&self.prepared, cross, 1.0, profile).line_count;
            if cross.is_finite() && line_count == self.min_lines && cross < self.min_lines_width {
                self.min_lines_width = cross;
            }
            line_count
        };
        if !cross_size.is_nan() {
            self.last_cross_bits = cross_bits;
            self.last_line_count = line_count;
            self.has_last = true;
        }
        (line_count as f64 * f64::from(line_height)) as f32
    }
}

#[derive(Debug)]
pub struct TextMeasureCache {
    /// `measure_key` → `text` → prepared vertical text + line-count memo.
    prepared_vertical: ClockMap<MeasureCacheKey, ClockMap<Arc<str>, CachedVerticalText>>,
    /// `measure_key` → `text` → unwrapped maximum line width for horizontal
    /// containers (independent of `cross_size` and `line_height`; drops
    /// `PreparedTextWithSegments` immediately after computing the scalar width).
    horizontal_widths: ClockMap<MeasureCacheKey, ClockMap<Arc<str>, f32>>,
    solve_epoch: u64,
    has_ephemeral_entries: bool,
    retained_bytes: usize,
    high_water_bytes: usize,
    evictions: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct MeasureCacheKey {
    identity: u64,
    epoch: u64,
}

const TEXT_MEASURE_CACHE_MEASURE_CAPACITY: usize = 64;
const TEXT_MEASURE_CACHE_TEXT_CAPACITY: usize = 128;
/// Byte budget across all retained prepared texts and cached horizontal widths.
/// The count caps alone left one huge `PreparedText` (or 64 measures x 128 of
/// them) unbounded in bytes.
const TEXT_MEASURE_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Charged bytes for one prepared vertical entry: key text plus pretext's
/// per-segment storage, estimated at 8 bytes per source byte
/// (segment widths scale with grapheme count) plus a fixed entry overhead.
/// Conservative by design.
fn prepared_charge(text: &str) -> usize {
    text.len().saturating_mul(8).saturating_add(256)
}

/// Charged bytes for one cached horizontal width entry: owned `Arc<str>` key
/// bytes plus entry overhead (no `PreparedTextWithSegments` is retained).
const SIZE_ENTRY_CHARGE: usize = 64;

fn horizontal_charge(text: &str) -> usize {
    text.len().saturating_add(SIZE_ENTRY_CHARGE)
}

impl TextMeasureCache {
    /// Create a new, empty text-measurement cache.
    pub fn new() -> Self {
        Self {
            prepared_vertical: ClockMap::new(),
            horizontal_widths: ClockMap::new(),
            solve_epoch: 0,
            has_ephemeral_entries: false,
            retained_bytes: 0,
            high_water_bytes: 0,
            evictions: 0,
        }
    }

    /// Drop all cached prepared text and measured sizes.
    pub fn clear(&mut self) {
        self.prepared_vertical.clear();
        self.horizontal_widths.clear();
        self.has_ephemeral_entries = false;
        self.retained_bytes = 0;
    }

    /// Drop all cached data and release map capacity (memory-pressure hook).
    pub fn trim(&mut self) {
        self.clear();
        self.prepared_vertical.shrink_to_fit();
        self.horizontal_widths.shrink_to_fit();
    }

    /// Current retained-byte/activity counters.
    #[must_use]
    pub fn stats(&self) -> TextMeasureCacheStats {
        TextMeasureCacheStats {
            retained_bytes: self.retained_bytes,
            high_water_bytes: self.high_water_bytes,
            evictions: self.evictions,
        }
    }

    fn charge(&mut self, bytes: usize) {
        self.retained_bytes = self.retained_bytes.saturating_add(bytes);
        self.high_water_bytes = self.high_water_bytes.max(self.retained_bytes);
    }

    fn uncharge(&mut self, bytes: usize) {
        self.uncharge_many(bytes, 1);
    }

    fn uncharge_many(&mut self, bytes: usize, entries: u64) {
        self.retained_bytes = self.retained_bytes.saturating_sub(bytes);
        self.evictions = self.evictions.saturating_add(entries);
    }

    /// Evict prepared vertical entries and then horizontal width entries in
    /// deterministic Clock order until the byte budget holds.
    fn enforce_byte_budget(&mut self) {
        while self.retained_bytes > TEXT_MEASURE_CACHE_MAX_BYTES {
            if let Some((text, _)) = evict_nested_one(&mut self.prepared_vertical) {
                self.uncharge(prepared_charge(&text));
                continue;
            }
            if let Some((text, _)) = evict_nested_one(&mut self.horizontal_widths) {
                self.uncharge(horizontal_charge(&text));
                continue;
            }
            break;
        }
    }

    pub(super) fn begin_solve(&mut self) {
        if self.has_ephemeral_entries {
            let mut purged_bytes = 0usize;
            self.prepared_vertical.retain(
                |key, _| key.epoch == 0,
                |_, texts| {
                    for text in texts.keys() {
                        purged_bytes = purged_bytes.saturating_add(prepared_charge(text));
                    }
                },
            );
            self.horizontal_widths.retain(
                |key, _| key.epoch == 0,
                |_, texts| {
                    for text in texts.keys() {
                        purged_bytes = purged_bytes.saturating_add(horizontal_charge(text));
                    }
                },
            );
            self.retained_bytes = self.retained_bytes.saturating_sub(purged_bytes);
            self.has_ephemeral_entries = false;
        }
        self.solve_epoch = self.solve_epoch.wrapping_add(1);
        if self.solve_epoch == 0 {
            self.solve_epoch = 1;
        }
    }

    fn measure_key(&self, measure: &dyn TextMeasure) -> MeasureCacheKey {
        MeasureCacheKey {
            identity: measure.cache_key(),
            epoch: if measure.cache_key_is_stable() {
                0
            } else {
                self.solve_epoch
            },
        }
    }
}

impl Default for TextMeasureCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Create an ephemeral cache for the non-`_with_cache` entry points.
///
/// A `TextMeasure`'s backwards-compatible default cache key is its address,
/// which can be recycled after the measure is dropped. Keeping that cache
/// across independent calls would allow stale text widths to be reused. The
/// public explicit-cache APIs retain their cache only when the caller has a
/// stable semantic key for its measure.
pub(super) fn default_text_cache() -> Rc<RefCell<TextMeasureCache>> {
    thread_local! {
        static DEFAULT_TEXT_CACHE: Rc<RefCell<TextMeasureCache>> =
            Rc::new(RefCell::new(TextMeasureCache::new()));
    }

    DEFAULT_TEXT_CACHE.with(Rc::clone)
}

/// Construct a cache owned by a retained solver or explicit caller.
pub(super) fn fresh_text_cache() -> Rc<RefCell<TextMeasureCache>> {
    Rc::new(RefCell::new(TextMeasureCache::new()))
}

pub(super) struct TextSizeInput<'a> {
    pub(super) text: &'a str,
    pub(super) measure: &'a dyn gpui_pretext::TextMeasure,
    pub(super) line_height: f32,
    pub(super) min: f32,
    pub(super) axis: Axis,
    pub(super) cross_size: f32,
    pub(super) profile: &'a EngineProfile,
    pub(super) options: &'a PrepareOptions,
}

/// Compute the size for a `Sizing::Text` node using gpui-pretext.
///
/// - In a **vertical** container (main axis = height): returns text height
///   with `cross_size` (the container's width) as `max_width`.
/// - In a **horizontal** container (main axis = width): returns the maximum
///   line width with no wrapping constraint.
///
/// Results and the intermediate [`PreparedText`] values are cached in the
/// provided [`TextMeasureCache`], which survives across `solve` calls when
/// shared by the caller.
pub(super) fn compute_text_size(
    input: TextSizeInput<'_>,
    cache: &RefCell<TextMeasureCache>,
) -> f32 {
    let mut cache = cache.borrow_mut();
    let measure_key = cache.measure_key(input.measure);

    match input.axis {
        Axis::Vertical => {
            // Fast-path: probe prepared vertical text by `&str` so steady-state
            // frames and resizes perform zero allocations and never thrash
            // width-keyed maps when text does not wrap.
            if let Some(by_text) = cache.prepared_vertical.get_mut_touch(&measure_key)
                && let Some(entry) = by_text.get_mut_touch(input.text)
            {
                return entry
                    .height(input.cross_size, input.line_height, input.profile)
                    .max(input.min);
            }

            if !cache.prepared_vertical.contains_key(&measure_key)
                && cache.prepared_vertical.len() >= TEXT_MEASURE_CACHE_MEASURE_CAPACITY
                && let Some((_, evicted)) = cache.prepared_vertical.evict_one()
            {
                for text in evicted.keys() {
                    cache.uncharge(prepared_charge(text));
                }
            }

            let mut evicted_charge = 0usize;
            let mut evicted_entries = 0u64;
            let prepared_map = cache
                .prepared_vertical
                .entry_or_insert_with(measure_key, ClockMap::new);
            if prepared_map.len() >= TEXT_MEASURE_CACHE_TEXT_CAPACITY
                && let Some((evicted_text, _)) = prepared_map.evict_one()
            {
                evicted_charge = evicted_charge.saturating_add(prepared_charge(&evicted_text));
                evicted_entries = evicted_entries.saturating_add(1);
            }

            let text_arc: Arc<str> = Arc::from(input.text);
            let mut entry = CachedVerticalText::new(
                prepare(input.text, input.measure, input.profile, input.options),
                input.profile,
            );
            let size = entry.height(input.cross_size, input.line_height, input.profile);
            prepared_map.insert(text_arc, entry);

            if measure_key.epoch != 0 {
                cache.has_ephemeral_entries = true;
            }
            cache.uncharge_many(evicted_charge, evicted_entries);
            cache.charge(prepared_charge(input.text));
            cache.enforce_byte_budget();
            size.max(input.min)
        }
        Axis::Horizontal => {
            // Fast-path: horizontal max line width depends on neither
            // `cross_size` nor `line_height`, so probe directly by `(measure_key, &str)`.
            if let Some(by_text) = cache.horizontal_widths.get_mut_touch(&measure_key)
                && let Some(&size) = by_text.get_touch(input.text)
            {
                return size.max(input.min);
            }

            // Compute unwrapped max width and drop `PreparedTextWithSegments`
            // immediately instead of retaining per-segment `String` buffers.
            let prepared =
                prepare_with_segments(input.text, input.measure, input.profile, input.options);
            let mut max_width = 0.0_f64;
            walk_line_ranges(&prepared, f64::MAX, input.profile, |line| {
                max_width = max_width.max(line.width);
            });
            drop(prepared);
            let size = max_width as f32;

            if !cache.horizontal_widths.contains_key(&measure_key)
                && cache.horizontal_widths.len() >= TEXT_MEASURE_CACHE_MEASURE_CAPACITY
                && let Some((_, evicted)) = cache.horizontal_widths.evict_one()
            {
                for text in evicted.keys() {
                    cache.uncharge(horizontal_charge(text));
                }
            }

            let mut evicted_charge = 0usize;
            let mut evicted_entries = 0u64;
            let width_map = cache
                .horizontal_widths
                .entry_or_insert_with(measure_key, ClockMap::new);
            if width_map.len() >= TEXT_MEASURE_CACHE_TEXT_CAPACITY
                && let Some((evicted_text, _)) = width_map.evict_one()
            {
                evicted_charge = evicted_charge.saturating_add(horizontal_charge(&evicted_text));
                evicted_entries = evicted_entries.saturating_add(1);
            }

            width_map.insert(Arc::from(input.text), size);

            if measure_key.epoch != 0 {
                cache.has_ephemeral_entries = true;
            }
            cache.uncharge_many(evicted_charge, evicted_entries);
            cache.charge(horizontal_charge(input.text));
            cache.enforce_byte_budget();
            size.max(input.min)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedMeasure(u64);

    impl gpui_pretext::TextMeasure for FixedMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64
        }

        fn cache_key(&self) -> u64 {
            self.0
        }

        fn cache_key_is_stable(&self) -> bool {
            true
        }
    }

    #[test]
    fn retained_text_cache_respects_byte_budget() {
        let cache = RefCell::new(TextMeasureCache::new());
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let measure = FixedMeasure(4242);
        // One huge text: charged above the whole byte budget, so its
        // prepared entry must be evicted right after use.
        let huge = "x".repeat(1_000_000);
        compute_text_size(
            TextSizeInput {
                text: &huge,
                measure: &measure,
                line_height: 16.0,
                min: 0.0,
                axis: Axis::Vertical,
                cross_size: 300.0,
                profile: &profile,
                options: &options,
            },
            &cache,
        );
        let stats = cache.borrow().stats();
        assert!(
            stats.retained_bytes <= TEXT_MEASURE_CACHE_MAX_BYTES,
            "{stats:?}"
        );
        assert!(stats.high_water_bytes >= stats.retained_bytes, "{stats:?}");
        assert!(stats.evictions > 0, "{stats:?}");
        // Many moderate texts plateau under the budget as well.
        for index in 0..400 {
            let text = "y".repeat(20_000) + &index.to_string();
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &measure,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Vertical,
                    cross_size: 300.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
        }
        let stats = cache.borrow().stats();
        assert!(
            stats.retained_bytes <= TEXT_MEASURE_CACHE_MAX_BYTES,
            "{stats:?}"
        );
        cache.borrow_mut().trim();
        assert_eq!(cache.borrow().stats().retained_bytes, 0);
    }

    #[test]
    fn retained_text_cache_is_bounded() {
        let cache = RefCell::new(TextMeasureCache::new());
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();

        for key in 0..=(TEXT_MEASURE_CACHE_MEASURE_CAPACITY as u64 + 1) {
            let measure = FixedMeasure(key);
            let text = format!("measure-{key}");
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &measure,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Vertical,
                    cross_size: 300.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
        }

        for index in 0..=(TEXT_MEASURE_CACHE_TEXT_CAPACITY + 1) {
            let measure = FixedMeasure(999);
            let text = format!("text-{index}");
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &measure,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Vertical,
                    cross_size: 300.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
        }

        for index in 0..=(TEXT_MEASURE_CACHE_TEXT_CAPACITY + 1) {
            let measure = FixedMeasure(1_000);
            let text = format!("horiz-{index}");
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &measure,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Horizontal,
                    cross_size: index as f32 + 1.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
        }

        let cache = cache.borrow();
        assert!(cache.prepared_vertical.len() <= TEXT_MEASURE_CACHE_MEASURE_CAPACITY);
        assert!(
            cache
                .prepared_vertical
                .values()
                .all(|texts| { texts.len() <= TEXT_MEASURE_CACHE_TEXT_CAPACITY })
        );
        assert!(cache.horizontal_widths.len() <= TEXT_MEASURE_CACHE_MEASURE_CAPACITY);
        assert!(
            cache
                .horizontal_widths
                .values()
                .all(|texts| texts.len() <= TEXT_MEASURE_CACHE_TEXT_CAPACITY)
        );
    }

    #[test]
    fn vertical_resize_does_not_thrash_cache_and_matches_uncached_layout() {
        let cache = RefCell::new(TextMeasureCache::new());
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let measure = FixedMeasure(77);
        let text = "The quick brown fox jumps over the lazy dog";
        let reference = prepare(text, &measure, &profile, &options);

        // Sweep widths downward (wrapping) and upward (unwrapping).
        for width in (5..=250).chain((5..=250).rev()) {
            let cross_size = width as f32;
            let got = compute_text_size(
                TextSizeInput {
                    text,
                    measure: &measure,
                    line_height: 18.0,
                    min: 0.0,
                    axis: Axis::Vertical,
                    cross_size,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
            let expected = layout(&reference, f64::from(cross_size), 18.0, &profile).height as f32;
            assert_eq!(got, expected, "mismatch at width={cross_size}");
        }

        let stats = cache.borrow().stats();
        assert_eq!(stats.evictions, 0, "resize sweep must not thrash cache");
        assert_eq!(cache.borrow().prepared_vertical.len(), 1);
    }

    #[test]
    fn horizontal_cache_ignores_cross_size_and_line_height() {
        use std::cell::Cell;

        struct CountingStableMeasure(Cell<usize>);
        impl gpui_pretext::TextMeasure for CountingStableMeasure {
            fn measure_width(&self, text: &str) -> f64 {
                self.0.set(self.0.get() + 1);
                text.chars().count() as f64 * 8.0
            }
            fn cache_key(&self) -> u64 {
                9001
            }
            fn cache_key_is_stable(&self) -> bool {
                true
            }
        }

        let cache = RefCell::new(TextMeasureCache::new());
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let measure = CountingStableMeasure(Cell::new(0));

        let first = compute_text_size(
            TextSizeInput {
                text: "Horizontal label",
                measure: &measure,
                line_height: 16.0,
                min: 0.0,
                axis: Axis::Horizontal,
                cross_size: 100.0,
                profile: &profile,
                options: &options,
            },
            &cache,
        );
        assert!(measure.0.get() > 0);
        measure.0.set(0);

        for step in 1..=50 {
            let next = compute_text_size(
                TextSizeInput {
                    text: "Horizontal label",
                    measure: &measure,
                    line_height: 12.0 + step as f32,
                    min: 0.0,
                    axis: Axis::Horizontal,
                    cross_size: 50.0 + step as f32 * 5.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
            assert_eq!(next, first);
        }
        assert_eq!(
            measure.0.get(),
            0,
            "horizontal cache must hit across cross_size and line_height changes"
        );
    }

    #[test]
    fn ephemeral_epochs_are_purged_on_begin_solve() {
        struct UnstableMeasure(u64);
        impl gpui_pretext::TextMeasure for UnstableMeasure {
            fn measure_width(&self, text: &str) -> f64 {
                text.chars().count() as f64 * 6.0
            }
            fn cache_key(&self) -> u64 {
                self.0
            }
            fn cache_key_is_stable(&self) -> bool {
                false
            }
        }

        let cache = RefCell::new(TextMeasureCache::new());
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let stable = FixedMeasure(123);
        let unstable = UnstableMeasure(456);

        cache.borrow_mut().begin_solve();
        compute_text_size(
            TextSizeInput {
                text: "stable-entry",
                measure: &stable,
                line_height: 16.0,
                min: 0.0,
                axis: Axis::Vertical,
                cross_size: 200.0,
                profile: &profile,
                options: &options,
            },
            &cache,
        );
        let stable_bytes = cache.borrow().stats().retained_bytes;

        for idx in 0..20 {
            cache.borrow_mut().begin_solve();
            let text = format!("ephemeral-entry-{idx}");
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &unstable,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Vertical,
                    cross_size: 200.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
            compute_text_size(
                TextSizeInput {
                    text: &text,
                    measure: &unstable,
                    line_height: 16.0,
                    min: 0.0,
                    axis: Axis::Horizontal,
                    cross_size: 200.0,
                    profile: &profile,
                    options: &options,
                },
                &cache,
            );
            // Only the current epoch's unstable entry plus the stable entry should exist.
            assert_eq!(cache.borrow().prepared_vertical.len(), 2);
            assert_eq!(cache.borrow().horizontal_widths.len(), 1);
        }

        // Next begin_solve purges all ephemeral entries, leaving only the stable entry.
        cache.borrow_mut().begin_solve();
        assert_eq!(cache.borrow().prepared_vertical.len(), 1);
        assert_eq!(cache.borrow().horizontal_widths.len(), 0);
        assert_eq!(cache.borrow().stats().retained_bytes, stable_bytes);
    }

    #[test]
    fn clock_eviction_is_deterministic_fifo_and_gives_hits_second_chance() {
        let mut map: ClockMap<u32, &'static str> = ClockMap::new();
        map.insert(10, "ten");
        map.insert(20, "twenty");
        map.insert(30, "thirty");

        // Touch key 10 so it gets a second chance; key 20 is now the oldest unreferenced entry.
        assert_eq!(map.get_touch(&10), Some(&"ten"));
        assert_eq!(map.evict_one(), Some((20, "twenty")));
        // Next eviction drops key 30 (still unreferenced), preserving key 10 until the second sweep.
        assert_eq!(map.evict_one(), Some((30, "thirty")));
        assert_eq!(map.evict_one(), Some((10, "ten")));
        assert_eq!(map.evict_one(), None);
    }
}
