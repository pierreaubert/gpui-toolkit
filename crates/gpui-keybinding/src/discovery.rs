use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::Hash;
use std::rc::Rc;

use crate::{
    DocumentedKeybinding, KeybindingCategory, KeymapPreset, format_key_label,
    registry::KeybindingRegistry,
};

/// Deterministic FIFO-evicting bounded map avoiding arbitrary `HashMap::keys().next()` eviction.
pub(crate) struct FifoMap<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K, V> Default for FifoMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> FifoMap<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

impl<K: Clone + Eq + Hash, V> FifoMap<K, V> {
    pub(crate) fn clear_and_shrink(&mut self) {
        self.map.clear();
        self.map.shrink_to_fit();
        self.order.clear();
        self.order.shrink_to_fit();
    }
    #[inline]
    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.get(key)
    }

    #[inline]
    pub(crate) fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.get_mut(key)
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let before = self.map.len();
        self.map.retain(|k, v| keep(k, v));
        if self.map.len() < before {
            self.order.retain(|k| self.map.contains_key(k));
        }
    }

    pub(crate) fn get_mut_or_insert_bounded(
        &mut self,
        key: K,
        capacity: usize,
        make: impl FnOnce() -> V,
    ) -> &mut V {
        if !self.map.contains_key(&key) {
            while self.map.len() >= capacity {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if self.map.remove(&oldest).is_some() {
                    break;
                }
            }
            self.order.push_back(key.clone());
            self.map.insert(key.clone(), make());
        }
        self.map.get_mut(&key).expect("just inserted or existed")
    }

    pub(crate) fn insert_bounded(&mut self, key: K, value: V, capacity: usize) {
        if let Some(existing) = self.map.get_mut(&key) {
            *existing = value;
            return;
        }
        while self.map.len() >= capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if self.map.remove(&oldest).is_some() {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }
}

/// A searchable command-palette row derived from documented keybindings.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandPaletteEntry {
    /// Display string for the key combination.
    pub key: Rc<str>,
    /// Optional raw GPUI key spec, when the provider exposed one.
    pub raw_key_spec: Option<Rc<str>>,
    /// Human-readable command description.
    pub description: Rc<str>,
    /// Category used for grouping and search.
    pub category: KeybindingCategory,
    search_index: Rc<str>,
    description_lower: Rc<str>,
    key_lower: Rc<str>,
    raw_lower: Rc<str>,
    category_lower: Rc<str>,
}

impl CommandPaletteEntry {
    /// Build a palette entry from a documented keybinding.
    pub fn from_binding(binding: &DocumentedKeybinding) -> Self {
        let key: Rc<str> = binding.key.as_str().into();
        let raw_key_spec: Option<Rc<str>> = binding.raw_key_spec.as_deref().map(Rc::<str>::from);
        let description: Rc<str> = binding.description.as_str().into();

        // Lowercase each field once and reuse the results for both the ranking
        // shortcuts and the combined search index.
        let key_lower: Rc<str> = binding.key.to_ascii_lowercase().into();
        let description_lower: Rc<str> = binding.description.to_ascii_lowercase().into();
        let raw_lower: Rc<str> = binding
            .raw_key_spec
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .into();
        let category_lower: Rc<str> = binding.category.name().to_ascii_lowercase().into();
        let context_lower = binding
            .normalized_context()
            .map_or(Cow::Borrowed(""), normalized_ascii_lowercase);

        let mut search_index = String::with_capacity(
            key_lower.len()
                + description_lower.len()
                + raw_lower.len()
                + category_lower.len()
                + context_lower.len()
                + 8,
        );
        push_lowered_text(&mut search_index, &key_lower);
        if !raw_lower.is_empty() {
            push_lowered_text(&mut search_index, &raw_lower);
            push_lowered_text(
                &mut search_index,
                &format_key_label(binding.raw_key_spec.as_deref().unwrap_or_default())
                    .to_ascii_lowercase(),
            );
        }
        push_lowered_text(&mut search_index, &description_lower);
        push_lowered_text(&mut search_index, &category_lower);
        push_lowered_text(&mut search_index, context_lower.as_ref());

        Self {
            key,
            raw_key_spec,
            description,
            category: binding.category.clone(),
            search_index: search_index.into(),
            description_lower,
            key_lower,
            raw_lower,
            category_lower,
        }
    }

    /// Precomputed lower-case text used by command-palette search.
    pub fn search_index(&self) -> &str {
        &self.search_index
    }
}

/// A which-key-style hint for the next key in a chord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeybindingHint {
    /// Display string for the next key.
    pub key: String,
    /// Raw key spec for the next key.
    pub raw_key_spec: String,
    /// Description when this key completes a command.
    pub description: Option<String>,
    /// Category of the terminal command, or the first child command.
    pub category: KeybindingCategory,
    /// True when pressing this key completes at least one command.
    pub is_terminal: bool,
    /// True when this key also prefixes longer chords.
    pub has_children: bool,
}

const HASH_K: u64 = 0x517c_c1b7_2722_0a95;

#[inline]
fn hash_word(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(5) ^ word).wrapping_mul(HASH_K)
}

#[inline]
fn hash_bytes_fast(mut hash: u64, bytes: &[u8]) -> u64 {
    // Mix length first as a domain separator so adjacent strings cannot collide
    // across boundary shifts (e.g., ("ab", "c") vs ("a", "bc")).
    hash = hash_word(hash, u64::try_from(bytes.len()).unwrap_or(u64::MAX));
    let (chunks, rem) = bytes.as_chunks::<8>();
    for &chunk in chunks {
        hash = hash_word(hash, u64::from_ne_bytes(chunk));
    }
    if !rem.is_empty() {
        let mut tail = 0u64;
        for (idx, &b) in rem.iter().enumerate() {
            tail |= u64::from(b) << (idx * 8);
        }
        hash = hash_word(hash, tail);
    }
    hash
}

#[inline]
fn hash_category(hash: u64, category: &KeybindingCategory) -> u64 {
    match category {
        KeybindingCategory::Navigation => hash_word(hash, 1),
        KeybindingCategory::Editing => hash_word(hash, 2),
        KeybindingCategory::FileOps => hash_word(hash, 3),
        KeybindingCategory::Formatting => hash_word(hash, 4),
        KeybindingCategory::View => hash_word(hash, 5),
        KeybindingCategory::Search => hash_word(hash, 6),
        KeybindingCategory::Playback => hash_word(hash, 7),
        KeybindingCategory::System => hash_word(hash, 8),
        KeybindingCategory::Custom(name) => hash_bytes_fast(hash_word(hash, 9), name.as_bytes()),
    }
}

fn documented_bindings_content_hash(bindings: &[DocumentedKeybinding]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash = hash_word(hash, u64::try_from(bindings.len()).unwrap_or(u64::MAX));
    for b in bindings {
        hash = hash_binding(hash, b);
    }
    hash
}

#[inline]
fn hash_binding(mut hash: u64, b: &DocumentedKeybinding) -> u64 {
    hash = hash_bytes_fast(hash, b.key.as_bytes());
    hash = hash_bytes_fast(
        hash,
        b.raw_key_spec.as_deref().unwrap_or_default().as_bytes(),
    );
    hash = hash_bytes_fast(hash, b.description.as_bytes());
    hash = hash_category(hash, &b.category);
    hash = hash_bytes_fast(hash, b.normalized_context().unwrap_or_default().as_bytes());
    hash
}

/// Lightweight O(1) content fingerprint for revision-keyed slice caches.
///
/// Samples slice length plus first, middle, and last bindings without
/// allocating so allocator address reuse across distinct slices sharing
/// `(ptr, len, revision)` cannot silently return stale hints.
fn bindings_revision_fingerprint(bindings: &[DocumentedKeybinding]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash = hash_word(hash, u64::try_from(bindings.len()).unwrap_or(u64::MAX));
    if let Some(first) = bindings.first() {
        hash = hash_binding(hash, first);
    }
    if bindings.len() > 2 {
        hash = hash_binding(hash, &bindings[bindings.len() / 2]);
    }
    if bindings.len() > 1
        && let Some(last) = bindings.last()
    {
        hash = hash_binding(hash, last);
    }
    hash
}

#[inline]
fn slice_identity_key<T>(slice: &[T]) -> (usize, usize) {
    (slice.as_ptr() as usize, slice.len())
}

const MAX_PALETTE_ENTRY_SETS: usize = 16;
const MAX_QUERIES_PER_SET: usize = 64;
const MAX_HINT_BINDING_SETS: usize = 32;
const MAX_HINT_PREFIXES_PER_SET: usize = 64;
const MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET: usize = 64;
const MAX_CACHED_QUERY_BYTES: usize = 256;

type PaletteQueryCache = FifoMap<Rc<str>, Rc<[CommandPaletteEntry]>>;
struct PaletteCacheEntry {
    // Retaining the source allocation makes the pointer identity key immune to
    // allocator address reuse while this cache entry exists.
    source: Rc<[CommandPaletteEntry]>,
    queries: PaletteQueryCache,
}
type PaletteSearchCache = FifoMap<(usize, usize), PaletteCacheEntry>;

type HintPrefixCache = FifoMap<Rc<str>, Rc<[KeybindingHint]>>;

struct HintsSliceCacheEntry {
    content_hash: u64,
    prefixes: HintPrefixCache,
}
type KeybindingHintsCache = FifoMap<(usize, usize), HintsSliceCacheEntry>;

struct HintsRcCacheEntry {
    // Retaining the source allocation pins the immutable slice address so
    // lookups avoid hashing any binding bytes.
    source: Rc<[DocumentedKeybinding]>,
    prefixes: HintPrefixCache,
}
type KeybindingHintsRcCache = FifoMap<(usize, usize), HintsRcCacheEntry>;

struct HintsRevisionCacheEntry {
    revision: u64,
    fingerprint: u64,
    prefixes: HintPrefixCache,
}
type KeybindingHintsRevisionCache = FifoMap<(usize, usize), HintsRevisionCacheEntry>;

type RegistryQueryCache<T> = HashMap<KeymapPreset, FifoMap<Rc<str>, Rc<[T]>>>;

fn insert_registry_cache<T>(
    cache: &RefCell<RegistryQueryCache<T>>,
    preset: KeymapPreset,
    key: &str,
    result: Rc<[T]>,
) {
    if key.len() > MAX_CACHED_QUERY_BYTES {
        return;
    }
    let mut cache = cache.borrow_mut();
    let entries = cache.entry(preset).or_default();
    entries.insert_bounded(
        Rc::<str>::from(key),
        result,
        MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET,
    );
}

thread_local! {
    static SEARCH_CACHE: RefCell<PaletteSearchCache> = RefCell::new(FifoMap::new());
    static HINTS_CACHE: RefCell<KeybindingHintsCache> = RefCell::new(FifoMap::new());
    static HINTS_RC_CACHE: RefCell<KeybindingHintsRcCache> = RefCell::new(FifoMap::new());
    static HINTS_REV_CACHE: RefCell<KeybindingHintsRevisionCache> = RefCell::new(FifoMap::new());
}

/// Clear and shrink all thread-local discovery caches on the current thread.
///
/// Useful for reclaiming cached query/hint allocations under memory pressure
/// or when closing long-lived windows.
pub fn clear_discovery_caches() {
    SEARCH_CACHE.with(|cache| cache.borrow_mut().clear_and_shrink());
    HINTS_CACHE.with(|cache| cache.borrow_mut().clear_and_shrink());
    HINTS_RC_CACHE.with(|cache| cache.borrow_mut().clear_and_shrink());
    HINTS_REV_CACHE.with(|cache| cache.borrow_mut().clear_and_shrink());
}

fn normalized_ascii_lowercase(value: &str) -> Cow<'_, str> {
    let trimmed = value.trim();
    if trimmed.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(trimmed.to_ascii_lowercase())
    } else {
        Cow::Borrowed(trimmed)
    }
}

/// Build deterministic command-palette entries from documented keybindings.
pub fn command_palette_entries(bindings: &[DocumentedKeybinding]) -> Vec<CommandPaletteEntry> {
    let mut entries: Vec<_> = bindings
        .iter()
        .map(CommandPaletteEntry::from_binding)
        .collect();
    sort_palette_entries(&mut entries);
    entries
}

/// Search command-palette entries.
///
/// Empty queries return all entries in their existing order. Non-empty queries
/// split on whitespace and require every token to match the precomputed search
/// index.
///
/// This is the convenience wrapper that returns a [`Vec`] for one-off queries;
/// prefer [`search_command_palette_cached`] for repeated (e.g. per-keystroke)
/// filtering to reuse the same allocation across calls.
pub fn search_command_palette(
    entries: &[CommandPaletteEntry],
    query: &str,
) -> Vec<CommandPaletteEntry> {
    let normalized = normalized_ascii_lowercase(query);
    build_command_palette_search(entries, normalized.as_ref())
}

fn sorted_palette_matches(
    entries: &[CommandPaletteEntry],
    normalized: &str,
) -> Vec<CommandPaletteEntry> {
    let single_token = [normalized];
    let owned_tokens: Vec<&str>;
    let tokens: &[&str] = if normalized.contains(char::is_whitespace) {
        owned_tokens = normalized.split_whitespace().collect();
        &owned_tokens
    } else {
        &single_token
    };
    if tokens.is_empty() {
        return entries.to_vec();
    }

    let mut scratch = SearchScratch::default();
    let mut matches: Vec<(usize, &CommandPaletteEntry)> = Vec::new();
    for entry in entries {
        if let Some(score) = score_entry(entry, normalized, tokens, &mut scratch) {
            matches.push((score, entry));
        }
    }
    matches.sort_by(|(score_a, a), (score_b, b)| {
        score_a
            .cmp(score_b)
            .then_with(|| a.category.name().cmp(b.category.name()))
            .then_with(|| a.description.cmp(&b.description))
            .then_with(|| a.key.cmp(&b.key))
    });
    matches
        .into_iter()
        .map(|(_, entry)| entry.clone())
        .collect()
}

fn build_command_palette_search(
    entries: &[CommandPaletteEntry],
    normalized: &str,
) -> Vec<CommandPaletteEntry> {
    if normalized.is_empty() {
        return entries.to_vec();
    }
    sorted_palette_matches(entries, normalized)
}

/// Cached version of [`search_command_palette`].
///
/// Results are stored in a thread-local cache keyed by the `Rc` slice identity
/// and the normalized query, and returned as an [`Rc`] slice so callers can
/// clone the handle cheaply.
///
/// Empty queries return the input `entries` handle directly without cloning.
pub fn search_command_palette_cached(
    entries: Rc<[CommandPaletteEntry]>,
    query: &str,
) -> Rc<[CommandPaletteEntry]> {
    let normalized = normalized_ascii_lowercase(query);
    let entries_key = slice_identity_key(&entries);

    SEARCH_CACHE.with(|cache| {
        if let Some(cached) = cache
            .borrow()
            .get(&entries_key)
            .and_then(|entry| entry.queries.get(normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let result: Rc<[CommandPaletteEntry]> = if normalized.is_empty() {
            Rc::clone(&entries)
        } else {
            sorted_palette_matches(&entries, normalized.as_ref()).into()
        };

        if normalized.len() <= MAX_CACHED_QUERY_BYTES {
            let mut cache = cache.borrow_mut();
            if cache.get(&entries_key).is_none() {
                // Reclaim entries whose external callers have all dropped their Rc.
                cache.retain(|_, entry| Rc::strong_count(&entry.source) > 1);
            }
            let entry =
                cache.get_mut_or_insert_bounded(entries_key, MAX_PALETTE_ENTRY_SETS, || {
                    PaletteCacheEntry {
                        source: Rc::clone(&entries),
                        queries: FifoMap::new(),
                    }
                });
            entry.queries.insert_bounded(
                Rc::<str>::from(normalized.as_ref()),
                Rc::clone(&result),
                MAX_QUERIES_PER_SET,
            );
        }
        result
    })
}

#[inline]
fn chord_part_has_modifier(part: &str) -> bool {
    (part.len() > 1 && (part.contains('-') || part.contains('+'))) || part.starts_with('⌘')
}

#[inline]
fn chord_part_needs_lowercase(part: &str) -> bool {
    chord_part_has_modifier(part) && part.bytes().any(|b| b.is_ascii_uppercase())
}

/// Compare an unnormalized chord stroke against an already-normalized expected
/// stroke without allocating.
#[inline]
fn chord_part_matches_normalized(actual: &str, expected_normalized: &str) -> bool {
    if chord_part_has_modifier(actual) {
        actual.eq_ignore_ascii_case(expected_normalized)
    } else {
        actual == expected_normalized
    }
}

/// Normalize a single chord stroke: modified strokes (`"Ctrl+K"`, `"Ctrl-K"`)
/// normalize case-insensitively to lowercase (`"ctrl+k"`, `"ctrl-k"`), while
/// unmodified single-key strokes (`"G"` vs `"g"`) preserve exact key case.
fn normalize_chord_part(part: &str) -> Cow<'_, str> {
    if chord_part_needs_lowercase(part) {
        Cow::Owned(part.to_ascii_lowercase())
    } else {
        Cow::Borrowed(part)
    }
}

/// Normalize a whitespace-separated chord prefix without allocating when the
/// input is already normalized (preserving zero-allocation cache hits).
fn normalize_chord_prefix(prefix: &str) -> Cow<'_, str> {
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        return Cow::Borrowed("");
    }
    let has_non_canonical_whitespace = trimmed
        .bytes()
        .any(|b| b.is_ascii_whitespace() && b != b' ')
        || trimmed.as_bytes().windows(2).any(|w| w == b"  ")
        || (!trimmed.is_ascii() && trimmed.chars().any(|c| c.is_whitespace() && c != ' '));
    let needs_owned =
        has_non_canonical_whitespace || trimmed.split_whitespace().any(chord_part_needs_lowercase);
    if !needs_owned {
        return Cow::Borrowed(trimmed);
    }
    let mut out = String::with_capacity(trimmed.len());
    for (i, part) in trimmed.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if chord_part_needs_lowercase(part) {
            for ch in part.chars() {
                out.push(ch.to_ascii_lowercase());
            }
        } else {
            out.push_str(part);
        }
    }
    Cow::Owned(out)
}

/// Build which-key-style next-key hints for a chord prefix.
///
/// `prefix` should use GPUI key-spec syntax such as `"ctrl-k"` or
/// `"ctrl-k ctrl-s"`. Bindings without `raw_key_spec` are still considered,
/// normalizing modifier case while preserving bare key case (`"G"` vs `"g"`).
///
/// This is the convenience wrapper that returns a [`Vec`] for one-off queries;
/// prefer `keybinding_hints_cached()` (or [`keybinding_hints_cached_rc`] /
/// [`KeybindingRegistry::keybinding_hints_cached`] for O(1) zero-hashing hits)
/// for repeated lookups.
pub fn keybinding_hints(bindings: &[DocumentedKeybinding], prefix: &str) -> Vec<KeybindingHint> {
    let prefix_normalized = normalize_chord_prefix(prefix);
    build_keybinding_hints(bindings, prefix_normalized.as_ref())
}

/// Cached version of [`keybinding_hints`] for immutable `Rc<[DocumentedKeybinding]>`
/// slices.
///
/// Because retaining the `Rc` guarantees the slice cannot be mutated or
/// deallocated while cached, lookups key strictly on `(ptr, len)` in O(1)
/// without hashing any binding strings.
pub fn keybinding_hints_cached_rc(
    bindings: Rc<[DocumentedKeybinding]>,
    prefix: &str,
) -> Rc<[KeybindingHint]> {
    let prefix_normalized = normalize_chord_prefix(prefix);
    let bindings_key = slice_identity_key(&bindings);

    HINTS_RC_CACHE.with(|cache| {
        if let Some(cached) = cache
            .borrow()
            .get(&bindings_key)
            .and_then(|entry| entry.prefixes.get(prefix_normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(&bindings, prefix_normalized.as_ref()).into();
        if prefix_normalized.len() <= MAX_CACHED_QUERY_BYTES {
            let mut cache = cache.borrow_mut();
            if cache.get(&bindings_key).is_none() {
                cache.retain(|_, entry| Rc::strong_count(&entry.source) > 1);
            }
            let entry =
                cache.get_mut_or_insert_bounded(bindings_key, MAX_HINT_BINDING_SETS, || {
                    HintsRcCacheEntry {
                        source: Rc::clone(&bindings),
                        prefixes: FifoMap::new(),
                    }
                });
            entry.prefixes.insert_bounded(
                Rc::<str>::from(prefix_normalized.as_ref()),
                Rc::clone(&result),
                MAX_HINT_PREFIXES_PER_SET,
            );
        }
        result
    })
}

/// Cached version of [`keybinding_hints`] keyed by slice identity and an
/// external monotonic `revision` (such as [`KeybindingRegistry::revision`]).
///
/// Steady-state lookups are O(1) with zero hashing of binding strings; callers
/// must advance `revision` whenever the contents of `bindings` change.
pub fn keybinding_hints_cached_with_revision(
    bindings: &[DocumentedKeybinding],
    revision: u64,
    prefix: &str,
) -> Rc<[KeybindingHint]> {
    let prefix_normalized = normalize_chord_prefix(prefix);
    let slice_key = slice_identity_key(bindings);
    let fingerprint = bindings_revision_fingerprint(bindings);

    HINTS_REV_CACHE.with(|cache| {
        if let Some(cached) = cache
            .borrow()
            .get(&slice_key)
            .filter(|entry| entry.revision == revision && entry.fingerprint == fingerprint)
            .and_then(|entry| entry.prefixes.get(prefix_normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(bindings, prefix_normalized.as_ref()).into();
        if prefix_normalized.len() <= MAX_CACHED_QUERY_BYTES {
            let mut cache = cache.borrow_mut();
            let entry = cache.get_mut_or_insert_bounded(slice_key, MAX_HINT_BINDING_SETS, || {
                HintsRevisionCacheEntry {
                    revision,
                    fingerprint,
                    prefixes: FifoMap::new(),
                }
            });
            if entry.revision != revision || entry.fingerprint != fingerprint {
                entry.revision = revision;
                entry.fingerprint = fingerprint;
                entry.prefixes.clear();
            }
            entry.prefixes.insert_bounded(
                Rc::<str>::from(prefix_normalized.as_ref()),
                Rc::clone(&result),
                MAX_HINT_PREFIXES_PER_SET,
            );
        }
        result
    })
}

/// Cached version of [`keybinding_hints`].
///
/// When `bindings` is backed by a slice already retained in the `Rc` cache
/// (populated via [`keybinding_hints_cached_rc`]), lookups hit in O(1) without
/// hashing. Otherwise, results are keyed by slice identity and a word-at-a-time
/// content hash so in-place mutations to a caller-owned slice are still
/// detected safely. For hot paths that hold an [`Rc`] or revision counter,
/// prefer [`keybinding_hints_cached_rc`], [`keybinding_hints_cached_with_revision`],
/// or [`KeybindingRegistry::keybinding_hints_cached`].
pub fn keybinding_hints_cached(
    bindings: &[DocumentedKeybinding],
    prefix: &str,
) -> Rc<[KeybindingHint]> {
    let prefix_normalized = normalize_chord_prefix(prefix);
    let slice_key = slice_identity_key(bindings);

    // O(1) zero-hashing fast path when the slice is pinned immutable in `HINTS_RC_CACHE`.
    let rc_hit = HINTS_RC_CACHE.with(|cache| {
        let found = {
            let borrow = cache.borrow();
            match borrow.get(&slice_key) {
                Some(entry) => {
                    if let Some(cached) = entry.prefixes.get(prefix_normalized.as_ref()) {
                        return Some(Rc::clone(cached));
                    }
                    true
                }
                None => false,
            }
        };
        if !found {
            return None;
        }
        // The slice is pinned immutable, so we can compute and cache the
        // new prefix without hashing any bindings.
        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(bindings, prefix_normalized.as_ref()).into();
        if prefix_normalized.len() <= MAX_CACHED_QUERY_BYTES
            && let Some(entry_mut) = cache.borrow_mut().get_mut(&slice_key)
        {
            entry_mut.prefixes.insert_bounded(
                Rc::<str>::from(prefix_normalized.as_ref()),
                Rc::clone(&result),
                MAX_HINT_PREFIXES_PER_SET,
            );
        }
        Some(result)
    });
    if let Some(result) = rc_hit {
        return result;
    }

    let content_hash = documented_bindings_content_hash(bindings);

    HINTS_CACHE.with(|cache| {
        if let Some(cached) = cache
            .borrow()
            .get(&slice_key)
            .filter(|entry| entry.content_hash == content_hash)
            .and_then(|entry| entry.prefixes.get(prefix_normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(bindings, prefix_normalized.as_ref()).into();
        if prefix_normalized.len() <= MAX_CACHED_QUERY_BYTES {
            let mut cache = cache.borrow_mut();
            let entry = cache.get_mut_or_insert_bounded(slice_key, MAX_HINT_BINDING_SETS, || {
                HintsSliceCacheEntry {
                    content_hash,
                    prefixes: FifoMap::new(),
                }
            });
            if entry.content_hash != content_hash {
                entry.content_hash = content_hash;
                entry.prefixes.clear();
            }
            entry.prefixes.insert_bounded(
                Rc::<str>::from(prefix_normalized.as_ref()),
                Rc::clone(&result),
                MAX_HINT_PREFIXES_PER_SET,
            );
        }
        result
    })
}

struct HintAccumulator<'a> {
    raw_key_spec: &'a str,
    terminal_binding: Option<&'a DocumentedKeybinding>,
    first_binding: &'a DocumentedKeybinding,
    has_children: bool,
}

impl<'a> HintAccumulator<'a> {
    #[inline]
    fn new(raw_key_spec: &'a str, binding: &'a DocumentedKeybinding, is_terminal: bool) -> Self {
        Self {
            raw_key_spec,
            terminal_binding: is_terminal.then_some(binding),
            first_binding: binding,
            has_children: !is_terminal,
        }
    }

    #[inline]
    fn merge(&mut self, binding: &'a DocumentedKeybinding, is_terminal: bool) {
        if is_terminal {
            self.terminal_binding = Some(binding);
        } else {
            self.has_children = true;
        }
    }

    fn into_hint(self) -> KeybindingHint {
        let is_terminal = self.terminal_binding.is_some();
        let meta_binding = self.terminal_binding.unwrap_or(self.first_binding);
        KeybindingHint {
            key: format_key_label(self.raw_key_spec).into_owned(),
            raw_key_spec: self.raw_key_spec.to_string(),
            description: is_terminal.then(|| meta_binding.description.clone()),
            category: meta_binding.category.clone(),
            is_terminal,
            has_children: self.has_children,
        }
    }
}

/// Build hints using GPUI's binding precedence: when the same completed chord
/// appears more than once, the later documented binding supplies its metadata.
fn build_keybinding_hints<'a>(
    bindings: &'a [DocumentedKeybinding],
    prefix: &'a str,
) -> Vec<KeybindingHint> {
    let mut hints: BTreeMap<Cow<'a, str>, HintAccumulator<'a>> = BTreeMap::new();
    // Avoid allocating a Vec<&str> for empty or single-stroke prefixes.
    let single_expected = [prefix];
    let owned_expected: Vec<&str>;
    let expected_parts: &[&str] = if prefix.is_empty() {
        &[]
    } else if !prefix.contains(char::is_whitespace) {
        &single_expected
    } else {
        owned_expected = prefix.split_whitespace().collect();
        &owned_expected
    };

    let mut stack_key_buf = [0u8; 64];

    for binding in bindings {
        let spec = binding.raw_key_spec.as_deref().unwrap_or(&binding.key);
        let mut parts = spec.split_whitespace();
        let mut prefix_matches = true;
        for &expected in expected_parts {
            let Some(actual) = parts.next() else {
                prefix_matches = false;
                break;
            };
            if !chord_part_matches_normalized(actual, expected) {
                prefix_matches = false;
                break;
            }
        }
        if !prefix_matches {
            continue;
        }

        let Some(next) = parts.next() else {
            if let Some(&last) = expected_parts.last() {
                if let Some(acc) = hints.get_mut(last) {
                    acc.merge(binding, true);
                } else {
                    hints.insert(
                        Cow::Borrowed(last),
                        HintAccumulator::new(last, binding, true),
                    );
                }
            }
            continue;
        };

        let completes_command = parts.next().is_none();
        if chord_part_needs_lowercase(next) {
            if next.len() <= stack_key_buf.len() {
                let buf = &mut stack_key_buf[..next.len()];
                buf.copy_from_slice(next.as_bytes());
                buf.make_ascii_lowercase();
                if let Ok(lowered) = std::str::from_utf8(buf) {
                    if let Some(acc) = hints.get_mut(lowered) {
                        acc.merge(binding, completes_command);
                    } else {
                        hints.insert(
                            Cow::Owned(lowered.to_owned()),
                            HintAccumulator::new(next, binding, completes_command),
                        );
                    }
                    continue;
                }
            }
            let next_key = normalize_chord_part(next);
            if let Some(acc) = hints.get_mut(next_key.as_ref()) {
                acc.merge(binding, completes_command);
            } else {
                hints.insert(
                    next_key,
                    HintAccumulator::new(next, binding, completes_command),
                );
            }
        } else if let Some(acc) = hints.get_mut(next) {
            acc.merge(binding, completes_command);
        } else {
            hints.insert(
                Cow::Borrowed(next),
                HintAccumulator::new(next, binding, completes_command),
            );
        }
    }

    hints
        .into_values()
        .map(HintAccumulator::into_hint)
        .collect()
}

impl KeybindingRegistry {
    /// Get cached command-palette entries for a preset.
    pub fn command_palette_entries(
        &self,
        preset: KeymapPreset,
    ) -> std::rc::Rc<[CommandPaletteEntry]> {
        self.get_palette_entries(preset)
    }

    /// Search cached command-palette entries for a preset.
    ///
    /// This convenience method returns a [`Vec`]. Use
    /// [`search_command_palette_cached`] to reuse the same allocation.
    pub fn search_command_palette(
        &self,
        preset: KeymapPreset,
        query: &str,
    ) -> Vec<CommandPaletteEntry> {
        self.search_command_palette_cached(preset, query).to_vec()
    }

    /// Cached search of command-palette entries for a preset.
    ///
    /// Stores results only in this registry's per-preset cache (without
    /// duplicating them into the standalone thread-local `SEARCH_CACHE`).
    pub fn search_command_palette_cached(
        &self,
        preset: KeymapPreset,
        query: &str,
    ) -> Rc<[CommandPaletteEntry]> {
        self.sync_provider_revision();
        let normalized = normalized_ascii_lowercase(query);

        if let Some(cached) = self
            .search_cache
            .borrow()
            .get(&preset)
            .and_then(|queries| queries.get(normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let entries = self.get_palette_entries(preset);
        let result: Rc<[CommandPaletteEntry]> = if normalized.is_empty() {
            entries
        } else {
            sorted_palette_matches(&entries, normalized.as_ref()).into()
        };
        insert_registry_cache(
            &self.search_cache,
            preset,
            normalized.as_ref(),
            Rc::clone(&result),
        );
        result
    }

    /// Build which-key-style next-key hints for a preset and chord prefix.
    ///
    /// This convenience method returns a [`Vec`]. Use
    /// `keybinding_hints_cached()` to reuse the same allocation.
    pub fn keybinding_hints(&self, preset: KeymapPreset, prefix: &str) -> Vec<KeybindingHint> {
        self.keybinding_hints_cached(preset, prefix).to_vec()
    }

    /// Cached which-key-style next-key hints for a preset and chord prefix.
    ///
    /// Returns an [`Rc`] slice so callers can clone the result cheaply.
    pub fn keybinding_hints_cached(
        &self,
        preset: KeymapPreset,
        prefix: &str,
    ) -> Rc<[KeybindingHint]> {
        self.sync_provider_revision();
        let prefix_normalized = normalize_chord_prefix(prefix);

        if let Some(cached) = self
            .hints_cache
            .borrow()
            .get(&preset)
            .and_then(|prefixes| prefixes.get(prefix_normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let docs = self.get_documented(preset);
        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(&docs, prefix_normalized.as_ref()).into();
        insert_registry_cache(
            &self.hints_cache,
            preset,
            prefix_normalized.as_ref(),
            Rc::clone(&result),
        );
        result
    }
}

fn push_lowered_text(out: &mut String, lowered: &str) {
    if lowered.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(lowered);
}

fn matches_word_boundary(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let bytes = haystack.as_bytes();
    for (idx, _) in haystack.match_indices(needle) {
        if idx == 0 {
            return true;
        }
        let prev = bytes[idx - 1];
        if !prev.is_ascii_alphanumeric() {
            return true;
        }
    }
    false
}

const NO_MATCH: usize = usize::MAX;

/// Reusable scratch buffers shared across all candidate entries during a
/// single palette search to eliminate per-entry `Vec` allocations.
#[derive(Default)]
struct SearchScratch {
    prev_row: Vec<usize>,
    curr_row: Vec<usize>,
    hay_chars: Vec<(usize, char, bool)>,
    needle_chars: Vec<char>,
}

#[inline]
fn is_word_start_byte(bytes: &[u8], byte_idx: usize) -> bool {
    byte_idx == 0 || !bytes[byte_idx - 1].is_ascii_alphanumeric()
}

/// $O(Q \cdot T)$ optimal minimum-span word-prefix / acronym subsequence
/// matcher for ASCII strings.
///
/// Every character in `needle_bytes` must either continue immediately after
/// the previously matched character (`i == prev + 1`) or begin a subsequent
/// word (`is_word_start_byte`). Tracks the maximum valid starting byte offset
/// reaching each `(k, i)` state so the resulting span `end_byte - start_byte`
/// is globally minimal.
fn word_subsequence_span_ascii(
    hay_bytes: &[u8],
    needle_bytes: &[u8],
    scratch: &mut SearchScratch,
) -> Option<usize> {
    let hay_len = hay_bytes.len();
    let needle_len = needle_bytes.len();
    if needle_len == 0 || needle_len > hay_len {
        return None;
    }

    scratch.prev_row.resize(hay_len, NO_MATCH);
    scratch.curr_row.resize(hay_len, NO_MATCH);

    let first_target = needle_bytes[0];
    let mut first_prev = NO_MATCH;
    for (i, &b) in hay_bytes.iter().enumerate() {
        if b == first_target && is_word_start_byte(hay_bytes, i) {
            scratch.prev_row[i] = i;
            if first_prev == NO_MATCH {
                first_prev = i;
            }
        } else if first_prev != NO_MATCH {
            scratch.prev_row[i] = NO_MATCH;
        }
    }
    if first_prev == NO_MATCH {
        return None;
    }
    if needle_len == 1 {
        return Some(0);
    }

    for (k, &target) in needle_bytes.iter().enumerate().skip(1) {
        if first_prev + (needle_len - k) >= hay_len {
            return None;
        }
        let prev = &scratch.prev_row;
        let curr = &mut scratch.curr_row;
        let mut best_prefix = prev[first_prev];
        let mut first_curr = NO_MATCH;

        for i in (first_prev + 1)..hay_len {
            let matched_start = if hay_bytes[i] == target {
                if is_word_start_byte(hay_bytes, i) {
                    best_prefix
                } else {
                    prev[i - 1]
                }
            } else {
                NO_MATCH
            };
            curr[i] = matched_start;
            if matched_start != NO_MATCH && first_curr == NO_MATCH {
                first_curr = i;
            }
            let p = prev[i];
            if p != NO_MATCH && p > best_prefix {
                best_prefix = p;
            }
        }

        if first_curr == NO_MATCH {
            return None;
        }
        std::mem::swap(&mut scratch.prev_row, &mut scratch.curr_row);
        first_prev = first_curr;
    }

    let mut min_span = usize::MAX;
    for (i, &start) in scratch.prev_row.iter().enumerate().skip(first_prev) {
        if start != NO_MATCH {
            min_span = min_span.min(i.saturating_sub(start));
        }
    }
    (min_span != usize::MAX).then_some(min_span)
}

fn populate_hay_chars(haystack: &str, out: &mut Vec<(usize, char, bool)>) {
    out.clear();
    let bytes = haystack.as_bytes();
    out.extend(haystack.char_indices().map(|(byte_idx, ch)| {
        let word_start = is_word_start_byte(bytes, byte_idx);
        (byte_idx, ch, word_start)
    }));
}

/// $O(Q \cdot T)$ optimal minimum-span word-prefix / acronym subsequence
/// matcher for general UTF-8 strings (reusing `scratch.hay_chars` populated
/// once per candidate entry).
fn word_subsequence_span_unicode(needle: &str, scratch: &mut SearchScratch) -> Option<usize> {
    scratch.needle_chars.clear();
    scratch.needle_chars.extend(needle.chars());
    let hay_len = scratch.hay_chars.len();
    let needle_len = scratch.needle_chars.len();
    if needle_len == 0 || needle_len > hay_len {
        return None;
    }

    scratch.prev_row.resize(hay_len, NO_MATCH);
    scratch.curr_row.resize(hay_len, NO_MATCH);

    let first_target = scratch.needle_chars[0];
    let mut first_prev = NO_MATCH;
    for (i, &(byte_idx, ch, word_start)) in scratch.hay_chars.iter().enumerate() {
        if ch == first_target && word_start {
            scratch.prev_row[i] = byte_idx;
            if first_prev == NO_MATCH {
                first_prev = i;
            }
        } else if first_prev != NO_MATCH {
            scratch.prev_row[i] = NO_MATCH;
        }
    }
    if first_prev == NO_MATCH {
        return None;
    }
    if needle_len == 1 {
        return Some(0);
    }

    for k in 1..needle_len {
        if first_prev + (needle_len - k) >= hay_len {
            return None;
        }
        let target = scratch.needle_chars[k];
        let hay_chars = &scratch.hay_chars;
        let prev = &scratch.prev_row;
        let curr = &mut scratch.curr_row;
        let mut best_prefix = prev[first_prev];
        let mut first_curr = NO_MATCH;

        for i in (first_prev + 1)..hay_len {
            let (_, ch, word_start) = hay_chars[i];
            let matched_start = if ch == target {
                if word_start { best_prefix } else { prev[i - 1] }
            } else {
                NO_MATCH
            };
            curr[i] = matched_start;
            if matched_start != NO_MATCH && first_curr == NO_MATCH {
                first_curr = i;
            }
            let p = prev[i];
            if p != NO_MATCH && p > best_prefix {
                best_prefix = p;
            }
        }

        if first_curr == NO_MATCH {
            return None;
        }
        std::mem::swap(&mut scratch.prev_row, &mut scratch.curr_row);
        first_prev = first_curr;
    }

    let mut min_span = usize::MAX;
    for (&(byte_idx, _, _), &start_byte) in scratch
        .hay_chars
        .iter()
        .zip(scratch.prev_row.iter())
        .skip(first_prev)
    {
        if start_byte != NO_MATCH {
            min_span = min_span.min(byte_idx.saturating_sub(start_byte));
        }
    }
    (min_span != usize::MAX).then_some(min_span)
}

#[cfg(test)]
fn word_subsequence_span(haystack: &str, needle: &str) -> Option<usize> {
    let mut scratch = SearchScratch::default();
    if haystack.is_ascii() {
        if !needle.is_ascii() {
            return None;
        }
        word_subsequence_span_ascii(haystack.as_bytes(), needle.as_bytes(), &mut scratch)
    } else {
        populate_hay_chars(haystack, &mut scratch.hay_chars);
        word_subsequence_span_unicode(needle, &mut scratch)
    }
}

fn score_entry(
    entry: &CommandPaletteEntry,
    normalized: &str,
    tokens: &[&str],
    scratch: &mut SearchScratch,
) -> Option<usize> {
    let len_tiebreak = entry.description_lower.len().min(999);

    if tokens
        .iter()
        .all(|token| entry.search_index.contains(token))
    {
        let rank_tier = if entry.description_lower.starts_with(normalized) {
            0
        } else if entry.key_lower.starts_with(normalized) {
            1
        } else if entry.raw_lower.starts_with(normalized) {
            2
        } else if entry.category_lower.starts_with(normalized) {
            3
        } else {
            4
        };
        let word_boundary_bonus = if tokens
            .iter()
            .all(|token| matches_word_boundary(&entry.description_lower, token))
        {
            0
        } else {
            1_000
        };
        return Some(rank_tier * 10_000 + word_boundary_bonus + len_tiebreak);
    }

    // Lowest tier (`rank_tier = 5`): word-prefix / acronym subsequence fuzzy match.
    let mut total_span = 0usize;
    let desc = entry.description_lower.as_ref();
    if desc.is_ascii() {
        let hay_bytes = desc.as_bytes();
        for &token in tokens {
            if !token.is_ascii() {
                return None;
            }
            let span = word_subsequence_span_ascii(hay_bytes, token.as_bytes(), scratch)?;
            total_span = total_span.saturating_add(span);
        }
    } else {
        populate_hay_chars(desc, &mut scratch.hay_chars);
        for &token in tokens {
            let span = word_subsequence_span_unicode(token, scratch)?;
            total_span = total_span.saturating_add(span);
        }
    }
    Some(5 * 10_000 + total_span.min(1_999) + len_tiebreak)
}

fn sort_palette_entries(entries: &mut [CommandPaletteEntry]) {
    entries.sort_by(|a, b| {
        a.category
            .name()
            .cmp(b.category.name())
            .then_with(|| a.description.cmp(&b.description))
            .then_with(|| a.key.cmp(&b.key))
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::KeyBinding;

    use super::*;
    use crate::{KeybindingProvider, KeymapPreset};

    fn docs() -> Vec<DocumentedKeybinding> {
        vec![
            DocumentedKeybinding::new("Ctrl+P", "Open command palette", KeybindingCategory::View)
                .with_raw_key_spec("ctrl-shift-p"),
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-s"),
            DocumentedKeybinding::new("Ctrl+K Ctrl+O", "Open folder", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-o"),
            DocumentedKeybinding::new(
                "Ctrl+K Ctrl+K",
                "Show keyboard shortcuts",
                KeybindingCategory::System,
            )
            .with_raw_key_spec("ctrl-k ctrl-k"),
        ]
    }

    #[test]
    fn command_palette_search_matches_description_category_and_key() {
        let entries = command_palette_entries(&docs());

        let by_description = search_command_palette(&entries, "palette");
        assert_eq!(by_description.len(), 1);
        assert_eq!(
            by_description[0].description.as_ref(),
            "Open command palette"
        );

        let by_category = search_command_palette(&entries, "file save");
        assert_eq!(by_category.len(), 1);
        assert_eq!(by_category[0].description.as_ref(), "Save all");

        let by_raw_key = search_command_palette(&entries, "ctrl-shift-p");
        assert_eq!(by_raw_key.len(), 1);
        assert_eq!(by_raw_key[0].key.as_ref(), "Ctrl+P");
    }

    #[test]
    fn keybinding_hints_group_chord_prefixes() {
        let hints = keybinding_hints(&docs(), "ctrl-k");
        let keys: Vec<_> = hints
            .iter()
            .map(|hint| hint.raw_key_spec.as_str())
            .collect();

        assert_eq!(keys, vec!["ctrl-k", "ctrl-o", "ctrl-s"]);
        assert!(hints[0].is_terminal);
        assert_eq!(
            hints[0].description.as_deref(),
            Some("Show keyboard shortcuts")
        );
        assert!(hints[1].is_terminal);
        assert!(hints[2].is_terminal);
    }

    struct CountingProvider {
        documented_calls: Rc<Cell<usize>>,
    }

    impl KeybindingProvider for CountingProvider {
        fn bindings(&self, _preset: KeymapPreset) -> Vec<KeyBinding> {
            Vec::new()
        }

        fn documented_bindings(&self, _preset: KeymapPreset) -> Vec<DocumentedKeybinding> {
            self.documented_calls
                .set(self.documented_calls.get().saturating_add(1));
            docs()
        }
    }

    #[test]
    fn registry_reuses_cached_documented_bindings_for_discovery() {
        let calls = Rc::new(Cell::new(0));
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: calls.clone(),
        });

        assert_eq!(
            registry
                .search_command_palette(KeymapPreset::Default, "palette")
                .len(),
            1
        );
        assert_eq!(
            registry
                .keybinding_hints(KeymapPreset::Default, "ctrl-k")
                .len(),
            3
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn command_palette_entry_exposes_search_index() {
        let binding = DocumentedKeybinding::new("Ctrl+P", "Open", KeybindingCategory::View);
        let entry = CommandPaletteEntry::from_binding(&binding);
        assert!(entry.search_index().contains("ctrl+p"));
    }

    #[test]
    fn command_palette_entry_indexes_when_context() {
        let binding = DocumentedKeybinding::new("Ctrl+S", "Save", KeybindingCategory::FileOps)
            .with_context("editorTextFocus");
        let entry = CommandPaletteEntry::from_binding(&binding);
        assert!(entry.search_index().contains("editortextfocus"));

        let without_context = CommandPaletteEntry::from_binding(&DocumentedKeybinding::new(
            "Ctrl+S",
            "Save",
            KeybindingCategory::FileOps,
        ));
        assert!(!without_context.search_index().contains("editortextfocus"));

        let entries = vec![entry];
        assert_eq!(search_command_palette(&entries, "editortextfocus").len(), 1);
    }

    #[test]
    fn keybinding_hints_cache_rebuilds_after_context_change() {
        let mut docs = docs();
        let before = keybinding_hints_cached(&docs, "ctrl-k");
        assert_eq!(before.len(), 3);

        docs[1] =
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-s")
                .with_context("editorTextFocus");

        let after = keybinding_hints_cached(&docs, "ctrl-k");
        assert!(!Rc::ptr_eq(&before, &after));
    }

    #[test]
    fn search_ranks_non_prefix_matches() {
        let entries = command_palette_entries(&docs());
        let results = search_command_palette(&entries, "all");
        assert!(!results.is_empty());
        assert_eq!(results[0].description.as_ref(), "Save all");
    }

    #[test]
    fn search_ranking_never_lets_short_substring_beat_long_prefix_and_supports_fuzzy() {
        let bindings = vec![
            DocumentedKeybinding::new(
                "Ctrl+1",
                "Open interactive multichannel audio analyzer workspace window",
                KeybindingCategory::View,
            ),
            DocumentedKeybinding::new("Ctrl+2", "Reopen tab", KeybindingCategory::View),
        ];
        let entries = command_palette_entries(&bindings);
        let results = search_command_palette(&entries, "open");
        assert_eq!(
            results[0].description.as_ref(),
            "Open interactive multichannel audio analyzer workspace window",
            "exact description prefix must outrank shorter mid-word substring match"
        );

        // Subsequence fuzzy tier finds abbreviated queries like "oim" ("Open interactive multichannel").
        let fuzzy = search_command_palette(&entries, "oim");
        assert_eq!(fuzzy.len(), 1);
        assert_eq!(
            fuzzy[0].description.as_ref(),
            "Open interactive multichannel audio analyzer workspace window"
        );
    }

    #[test]
    fn keybinding_hints_normalize_modifiers_while_preserving_bare_key_case() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps),
            DocumentedKeybinding::new("g g", "Go to top", KeybindingCategory::Navigation)
                .with_raw_key_spec("g g"),
            DocumentedKeybinding::new("G b", "Go back", KeybindingCategory::Navigation)
                .with_raw_key_spec("G b"),
        ];

        // Modified prefix normalizes case-insensitively ("ctrl+k" matches "Ctrl+K").
        let lower_mod = keybinding_hints(&bindings, "ctrl+k");
        let upper_mod = keybinding_hints(&bindings, "Ctrl+K");
        assert_eq!(lower_mod.len(), 1);
        assert_eq!(lower_mod, upper_mod);
        assert_eq!(lower_mod[0].description.as_deref(), Some("Save all"));

        // Bare single-key chord prefixes preserve exact case ("g" vs "G").
        let lower_g = keybinding_hints(&bindings, "g");
        assert_eq!(lower_g.len(), 1);
        assert_eq!(lower_g[0].description.as_deref(), Some("Go to top"));

        let upper_g = keybinding_hints(&bindings, "G");
        assert_eq!(upper_g.len(), 1);
        assert_eq!(upper_g[0].description.as_deref(), Some("Go back"));
    }

    #[test]
    fn registry_search_cached_does_not_duplicate_into_tls_search_cache() {
        SEARCH_CACHE.with(|cache| cache.borrow_mut().clear());
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        });
        let res = registry.search_command_palette_cached(KeymapPreset::Default, "palette");
        assert_eq!(res.len(), 1);
        assert!(SEARCH_CACHE.with(|cache| cache.borrow().is_empty()));
    }

    #[test]
    fn search_command_palette_cache_hit_returns_same_rc() {
        let entries: Rc<_> = command_palette_entries(&docs()).into();
        let a = search_command_palette_cached(Rc::clone(&entries), "palette");
        let b = search_command_palette_cached(Rc::clone(&entries), "palette");
        assert!(Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn vec_discovery_wrappers_do_not_populate_thread_local_caches() {
        SEARCH_CACHE.with(|cache| cache.borrow_mut().clear());
        HINTS_CACHE.with(|cache| cache.borrow_mut().clear());

        let docs = docs();
        let entries = command_palette_entries(&docs);
        let results = search_command_palette(&entries, "save");
        assert_eq!(results.len(), 1);
        assert!(SEARCH_CACHE.with(|cache| cache.borrow().is_empty()));

        let hints = keybinding_hints(&docs, "ctrl-k");
        assert_eq!(hints.len(), 3);
        assert!(HINTS_CACHE.with(|cache| cache.borrow().is_empty()));
    }

    #[test]
    fn keybinding_hints_cache_hit_returns_same_rc() {
        let docs = docs();
        let a = keybinding_hints_cached(&docs, "ctrl-k");
        let b = keybinding_hints_cached(&docs, "ctrl-k");
        assert!(Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn keybinding_hints_cache_normalizes_prefix_before_matching() {
        let docs = docs();
        let uppercase = keybinding_hints_cached(&docs, "Ctrl-K");
        let lowercase = keybinding_hints_cached(&docs, "ctrl-k");

        assert!(!uppercase.is_empty());
        assert_eq!(uppercase.as_ref(), lowercase.as_ref());
        assert!(Rc::ptr_eq(&uppercase, &lowercase));
    }

    #[test]
    fn keybinding_hints_cache_rebuilds_after_binding_mutation() {
        let mut docs = docs();
        let before = keybinding_hints_cached(&docs, "ctrl-k");
        assert!(before.iter().any(|hint| hint.raw_key_spec == "ctrl-s"));

        let raw_key_spec = docs[1]
            .raw_key_spec
            .as_mut()
            .expect("fixture has a raw key spec");
        raw_key_spec.replace_range(.., "ctrl-k ctrl-x");

        let after = keybinding_hints_cached(&docs, "ctrl-k");
        assert!(after.iter().any(|hint| hint.raw_key_spec == "ctrl-x"));
        assert!(!Rc::ptr_eq(&before, &after));
    }

    #[test]
    fn registry_keybinding_hints_cache_normalizes_prefix_before_matching() {
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        });

        let uppercase = registry.keybinding_hints_cached(KeymapPreset::Default, "Ctrl-K");
        let lowercase = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");

        assert!(!uppercase.is_empty());
        assert_eq!(uppercase.as_ref(), lowercase.as_ref());
        assert!(Rc::ptr_eq(&uppercase, &lowercase));
    }

    #[test]
    fn keybinding_hints_terminal_when_prefix_matches_full_binding() {
        let binding = DocumentedKeybinding::new("Ctrl+X", "Cut", KeybindingCategory::Editing)
            .with_raw_key_spec("ctrl-x");
        let hints = keybinding_hints(&[binding], "ctrl-x");
        assert_eq!(hints.len(), 1);
        assert!(hints[0].is_terminal);
        assert_eq!(hints[0].description.as_deref(), Some("Cut"));
    }

    #[test]
    fn keybinding_hints_marks_non_terminal_chords() {
        let binding = DocumentedKeybinding::new(
            "Ctrl+K Ctrl+X Ctrl+Y",
            "Deep chord",
            KeybindingCategory::Editing,
        )
        .with_raw_key_spec("ctrl-k ctrl-x ctrl-y");
        let hints = keybinding_hints(&[binding], "ctrl-k");
        assert_eq!(hints.len(), 1);
        assert!(!hints[0].is_terminal);
        assert!(hints[0].has_children);
    }

    #[test]
    fn keybinding_hints_use_later_binding_for_duplicate_terminal_chords() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "First", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-s"),
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Later", KeybindingCategory::System)
                .with_raw_key_spec("ctrl-k ctrl-s"),
        ];

        let hints = keybinding_hints(&bindings, "ctrl-k");
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].description.as_deref(), Some("Later"));
        assert_eq!(hints[0].category, KeybindingCategory::System);
    }

    #[test]
    fn counting_provider_bindings_returns_empty() {
        let provider = CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        };
        assert!(provider.bindings(KeymapPreset::Default).is_empty());
    }

    #[test]
    fn registry_command_palette_entries() {
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        });
        assert!(
            !registry
                .command_palette_entries(KeymapPreset::Default)
                .is_empty()
        );
    }

    #[test]
    fn registry_search_and_hints_caches_reuse_rc() {
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        });
        let a = registry.search_command_palette_cached(KeymapPreset::Default, "palette");
        let b = registry.search_command_palette_cached(KeymapPreset::Default, "palette");
        assert!(Rc::ptr_eq(&a, &b));

        let c = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        let d = registry.keybinding_hints_cached(KeymapPreset::Default, "ctrl-k");
        assert!(Rc::ptr_eq(&c, &d));
    }

    #[test]
    fn registry_discovery_caches_evict_single_entries_when_the_per_preset_cap_is_exceeded() {
        let mut registry = KeybindingRegistry::new();
        registry.register(CountingProvider {
            documented_calls: Rc::new(Cell::new(0)),
        });

        for index in 0..=MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET {
            let query = format!("query-{index}");
            registry.search_command_palette_cached(KeymapPreset::Default, &query);
        }
        // Single-entry eviction keeps the map at the cap instead of dropping
        // every hot entry on one cold query.
        assert_eq!(
            registry.search_cache.borrow()[&KeymapPreset::Default].len(),
            MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET
        );

        for index in 0..=MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET {
            let prefix = format!("ctrl-{index}");
            registry.keybinding_hints_cached(KeymapPreset::Default, &prefix);
        }
        assert_eq!(
            registry.hints_cache.borrow()[&KeymapPreset::Default].len(),
            MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET
        );
    }

    #[test]
    fn word_subsequence_span_semantics_and_optimal_minimum_span() {
        assert_eq!(
            word_subsequence_span("open command palette", "ocp"),
            Some(13)
        );
        assert_eq!(
            word_subsequence_span("open command palette", "opcp"),
            Some(13)
        );
        assert_eq!(
            word_subsequence_span("open command palette", "open"),
            Some(3)
        );
        assert_eq!(word_subsequence_span("open command palette", "c"), Some(0));
        assert_eq!(word_subsequence_span("open command palette", ""), None);
        assert_eq!(word_subsequence_span("", "o"), None);

        // Mid-word letters must not match.
        assert_eq!(word_subsequence_span("open command palette", "om"), None);
        assert_eq!(word_subsequence_span("open command palette", "npa"), None);

        // Optimal DP picks the tighter span ("apple bar" = 6) over "alpha ... bar" (12).
        assert_eq!(word_subsequence_span("alpha apple bar", "ab"), Some(6));

        // Non-ASCII UTF-8 strings use the Unicode DP path and preserve byte spans.
        let unicode_hay = "über öffnen café";
        let expected_span = unicode_hay.find('c').unwrap();
        assert_eq!(
            word_subsequence_span(unicode_hay, "üöc"),
            Some(expected_span)
        );
        assert_eq!(word_subsequence_span("ascii only", "ü"), None);
    }

    #[test]
    fn word_subsequence_span_handles_adversarial_backtracking_in_polynomial_time() {
        // 32 words starting with 'a' followed by 'b'; naive recursive
        // backtracking explores C(32, 16) = 601,080,390 branches on a miss.
        let haystack = format!("{}b", "a ".repeat(32));
        let miss_needle = format!("{}c", "a".repeat(16));
        let hit_needle = format!("{}b", "a".repeat(16));

        assert_eq!(word_subsequence_span(&haystack, &miss_needle), None);
        // Tightest match starts at the 17th 'a' (byte 32) and ends at 'b' (byte 64).
        assert_eq!(word_subsequence_span(&haystack, &hit_needle), Some(32));

        let bindings = vec![DocumentedKeybinding::new(
            "Ctrl+A",
            haystack,
            KeybindingCategory::Editing,
        )];
        let entries = command_palette_entries(&bindings);
        assert!(search_command_palette(&entries, &miss_needle).is_empty());
        assert_eq!(search_command_palette(&entries, &hit_needle).len(), 1);
    }

    #[test]
    fn keybinding_hints_cached_rc_and_slice_fast_path() {
        clear_discovery_caches();
        let rc_docs: Rc<[DocumentedKeybinding]> = docs().into();

        let a = keybinding_hints_cached_rc(Rc::clone(&rc_docs), "ctrl-k");
        let b = keybinding_hints_cached_rc(Rc::clone(&rc_docs), "ctrl-k");
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(a.len(), 3);

        // Passing the borrowed slice of a pinned Rc hits `HINTS_RC_CACHE` directly.
        let via_slice = keybinding_hints_cached(&rc_docs, "ctrl-k");
        assert!(Rc::ptr_eq(&a, &via_slice));
        assert!(HINTS_CACHE.with(|cache| cache.borrow().is_empty()));

        // A new prefix through `keybinding_hints_cached` also populates `HINTS_RC_CACHE`
        // without falling back to content hashing.
        let via_slice_new_prefix = keybinding_hints_cached(&rc_docs, "ctrl-k ctrl-s");
        assert_eq!(via_slice_new_prefix.len(), 1);
        assert!(HINTS_CACHE.with(|cache| cache.borrow().is_empty()));
        let via_rc_same_prefix = keybinding_hints_cached_rc(Rc::clone(&rc_docs), "ctrl-k ctrl-s");
        assert!(Rc::ptr_eq(&via_slice_new_prefix, &via_rc_same_prefix));
    }

    #[test]
    fn keybinding_hints_cached_with_revision_rebuilds_only_on_revision_change() {
        clear_discovery_caches();
        let mut docs = docs();

        let a = keybinding_hints_cached_with_revision(&docs, 1, "ctrl-k");
        let b = keybinding_hints_cached_with_revision(&docs, 1, "ctrl-k");
        assert!(Rc::ptr_eq(&a, &b));

        docs[1]
            .raw_key_spec
            .as_mut()
            .unwrap()
            .replace_range(.., "ctrl-k ctrl-x");

        // Advancing revision invalidates cached hints in O(1).
        let c = keybinding_hints_cached_with_revision(&docs, 2, "ctrl-k");
        assert!(!Rc::ptr_eq(&a, &c));
        assert!(c.iter().any(|hint| hint.raw_key_spec == "ctrl-x"));
    }

    #[test]
    fn keybinding_hints_cached_with_revision_prevents_same_address_aba_stale_hits() {
        clear_discovery_caches();
        let mut docs = vec![
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save all", KeybindingCategory::FileOps)
                .with_raw_key_spec("ctrl-k ctrl-s"),
            DocumentedKeybinding::new("Ctrl+K Ctrl+C", "Comment", KeybindingCategory::Editing)
                .with_raw_key_spec("ctrl-k ctrl-c"),
        ];

        let first = keybinding_hints_cached_with_revision(&docs, 1, "ctrl-k");
        assert!(first.iter().any(|hint| hint.raw_key_spec == "ctrl-s"));

        // Overwrite in place at the exact same `(ptr, len)` while keeping
        // `revision == 1` (simulating allocator pointer reuse across slices).
        docs[0] = DocumentedKeybinding::new("Ctrl+K Ctrl+Q", "Quit", KeybindingCategory::System)
            .with_raw_key_spec("ctrl-k ctrl-q");

        let second = keybinding_hints_cached_with_revision(&docs, 1, "ctrl-k");
        assert!(!Rc::ptr_eq(&first, &second));
        assert!(second.iter().any(|hint| hint.raw_key_spec == "ctrl-q"));
        assert!(!second.iter().any(|hint| hint.raw_key_spec == "ctrl-s"));

        let third = keybinding_hints_cached_with_revision(&docs, 1, "ctrl-k");
        assert!(Rc::ptr_eq(&second, &third));
    }

    #[test]
    fn clear_discovery_caches_oversized_queries_and_dead_rc_pruning() {
        clear_discovery_caches();

        // Populate a temporary Rc set and drop it; inserting a second set should
        // prune the dead entry instead of retaining it in TLS.
        {
            let temp_entries: Rc<[CommandPaletteEntry]> = command_palette_entries(&docs()).into();
            let _ = search_command_palette_cached(temp_entries, "palette");
        }
        let live_entries: Rc<[CommandPaletteEntry]> = command_palette_entries(&docs()).into();
        let _ = search_command_palette_cached(Rc::clone(&live_entries), "palette");
        assert_eq!(SEARCH_CACHE.with(|cache| cache.borrow().len()), 1);

        // Oversized queries (> MAX_CACHED_QUERY_BYTES) still work without
        // populating the TLS cache.
        let huge_query = "x".repeat(MAX_CACHED_QUERY_BYTES + 32);
        assert!(search_command_palette_cached(Rc::clone(&live_entries), &huge_query).is_empty());
        assert_eq!(
            SEARCH_CACHE.with(|cache| cache
                .borrow()
                .get(&slice_identity_key(&live_entries))
                .unwrap()
                .queries
                .len()),
            1
        );

        let docs_rc: Rc<[DocumentedKeybinding]> = docs().into();
        let _ = keybinding_hints_cached_rc(Rc::clone(&docs_rc), "ctrl-k");
        let _ = keybinding_hints_cached_with_revision(&docs_rc, 1, "ctrl-k");
        clear_discovery_caches();

        assert!(SEARCH_CACHE.with(|cache| cache.borrow().is_empty()));
        assert!(HINTS_CACHE.with(|cache| cache.borrow().is_empty()));
        assert!(HINTS_RC_CACHE.with(|cache| cache.borrow().is_empty()));
        assert!(HINTS_REV_CACHE.with(|cache| cache.borrow().is_empty()));
    }

    #[test]
    fn build_keybinding_hints_merges_terminal_and_non_terminal_chords_and_uppercase_keys() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+K Ctrl+X Ctrl+Y", "Deep", KeybindingCategory::Editing),
            DocumentedKeybinding::new("Ctrl+K Ctrl+X", "Shallow", KeybindingCategory::System),
            DocumentedKeybinding::new("Ctrl+K Ctrl+S", "Save first", KeybindingCategory::FileOps),
            DocumentedKeybinding::new(
                "Ctrl+K Ctrl+S Ctrl+A",
                "Save as",
                KeybindingCategory::FileOps,
            ),
        ];

        let hints = keybinding_hints(&bindings, "Ctrl+K");
        assert_eq!(hints.len(), 2);

        // Sorted by normalized key: "ctrl+s" then "ctrl+x".
        assert_eq!(hints[0].raw_key_spec, "Ctrl+S");
        assert!(hints[0].is_terminal);
        assert!(hints[0].has_children);
        assert_eq!(hints[0].description.as_deref(), Some("Save first"));
        assert_eq!(hints[0].category, KeybindingCategory::FileOps);

        assert_eq!(hints[1].raw_key_spec, "Ctrl+X");
        assert!(hints[1].is_terminal);
        assert!(hints[1].has_children);
        assert_eq!(hints[1].description.as_deref(), Some("Shallow"));
        assert_eq!(hints[1].category, KeybindingCategory::System);
    }
}
