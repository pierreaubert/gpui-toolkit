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

    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

impl<K: Clone + Eq + Hash, V> FifoMap<K, V> {
    #[inline]
    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.get(key)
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
        let raw_key_spec: Option<Rc<str>> =
            binding.raw_key_spec.as_deref().map(Rc::<str>::from);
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
        let context_lower: Rc<str> = binding
            .normalized_context()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .into();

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
        push_lowered_text(&mut search_index, &context_lower);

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

/// Fast allocation-free pointer + 64-bit content hash key for a slice of
/// documented bindings.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct DocumentedBindingsKey {
    data: usize,
    len: usize,
    content_hash: u64,
}

#[inline]
fn fnv_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash ^= 0xff;
    hash.wrapping_mul(0x0100_0000_01b3)
}

fn documented_bindings_key(bindings: &[DocumentedKeybinding]) -> DocumentedBindingsKey {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for b in bindings {
        hash = fnv_mix(hash, b.key.as_bytes());
        hash = fnv_mix(
            hash,
            b.raw_key_spec.as_deref().unwrap_or_default().as_bytes(),
        );
        hash = fnv_mix(hash, b.description.as_bytes());
        hash = fnv_mix(hash, b.category.name().as_bytes());
        hash = fnv_mix(hash, b.normalized_context().unwrap_or_default().as_bytes());
    }
    DocumentedBindingsKey {
        data: bindings.as_ptr() as usize,
        len: bindings.len(),
        content_hash: hash,
    }
}

fn palette_entries_key(entries: &[CommandPaletteEntry]) -> (usize, usize) {
    (entries.as_ptr() as usize, entries.len())
}

type PaletteQueryCache = FifoMap<String, Rc<[CommandPaletteEntry]>>;
struct PaletteCacheEntry {
    // Retaining the source allocation makes the pointer identity key immune to
    // allocator address reuse while this cache entry exists.
    _source: Rc<[CommandPaletteEntry]>,
    queries: PaletteQueryCache,
}
type PaletteSearchCache = FifoMap<(usize, usize), PaletteCacheEntry>;
type HintPrefixCache = FifoMap<String, Rc<[KeybindingHint]>>;
type KeybindingHintsCache = FifoMap<DocumentedBindingsKey, HintPrefixCache>;

const MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET: usize = 64;

type RegistryQueryCache<T> = HashMap<KeymapPreset, FifoMap<String, Rc<[T]>>>;

fn insert_registry_cache<T>(
    cache: &RefCell<RegistryQueryCache<T>>,
    preset: KeymapPreset,
    key: String,
    result: Rc<[T]>,
) {
    let mut cache = cache.borrow_mut();
    let entries = cache.entry(preset).or_default();
    entries.insert_bounded(key, result, MAX_REGISTRY_CACHE_ENTRIES_PER_PRESET);
}

thread_local! {
    static SEARCH_CACHE: RefCell<PaletteSearchCache> = RefCell::new(FifoMap::new());
    static HINTS_CACHE: RefCell<KeybindingHintsCache> = RefCell::new(FifoMap::new());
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
    let mut matches: Vec<_> = entries
        .iter()
        .filter_map(|entry| {
            score_entry(entry, normalized, normalized.split_whitespace())
                .map(|score| (score, entry))
        })
        .collect();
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
/// Results are stored in a thread-local cache keyed by a hash of the entries and
/// the normalized query, and returned as an [`Rc`] slice so callers can clone
/// the handle cheaply.
///
/// Empty queries return the input `entries` handle directly without cloning.
pub fn search_command_palette_cached(
    entries: Rc<[CommandPaletteEntry]>,
    query: &str,
) -> Rc<[CommandPaletteEntry]> {
    let normalized = normalized_ascii_lowercase(query);
    const MAX_PALETTE_ENTRY_SETS: usize = 16;
    const MAX_QUERIES_PER_SET: usize = 64;
    let entries_key = palette_entries_key(&entries);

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

        let mut cache = cache.borrow_mut();
        let entry = cache.get_mut_or_insert_bounded(entries_key, MAX_PALETTE_ENTRY_SETS, || {
            PaletteCacheEntry {
                _source: Rc::clone(&entries),
                queries: FifoMap::new(),
            }
        });
        entry.queries.insert_bounded(
            normalized.into_owned(),
            Rc::clone(&result),
            MAX_QUERIES_PER_SET,
        );
        result
    })
}

/// Normalize a single chord stroke: modified strokes (`"Ctrl+K"`, `"Ctrl-K"`)
/// normalize case-insensitively to lowercase (`"ctrl+k"`, `"ctrl-k"`), while
/// unmodified single-key strokes (`"G"` vs `"g"`) preserve exact key case.
fn normalize_chord_part(part: &str) -> Cow<'_, str> {
    let has_modifier = (part.len() > 1 && (part.contains('-') || part.contains('+')))
        || part.starts_with("⌘");
    if has_modifier && part.bytes().any(|b| b.is_ascii_uppercase()) {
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
    let needs_owned = trimmed.split_whitespace().enumerate().any(|(idx, part)| {
        let _ = idx;
        matches!(normalize_chord_part(part), Cow::Owned(_))
    }) || trimmed.as_bytes().windows(2).any(|w| w[0].is_ascii_whitespace() && w[1].is_ascii_whitespace());
    if !needs_owned {
        return Cow::Borrowed(trimmed);
    }
    let mut out = String::with_capacity(trimmed.len());
    for (i, part) in trimmed.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&normalize_chord_part(part));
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
/// prefer `keybinding_hints_cached()` for repeated lookups (e.g. per-keystroke
/// chord overlays) to reuse the same allocation across calls.
pub fn keybinding_hints(bindings: &[DocumentedKeybinding], prefix: &str) -> Vec<KeybindingHint> {
    let prefix_normalized = normalize_chord_prefix(prefix);
    build_keybinding_hints(bindings, prefix_normalized.as_ref())
}

/// Cached version of [`keybinding_hints`].
///
/// Results are stored in a thread-local cache keyed by a pointer + 64-bit
/// content hash of the bindings and the normalized prefix, and returned as an
/// [`Rc`] slice so callers can clone the handle cheaply.
pub fn keybinding_hints_cached(
    bindings: &[DocumentedKeybinding],
    prefix: &str,
) -> Rc<[KeybindingHint]> {
    const MAX_HINT_BINDING_SETS: usize = 32;
    const MAX_HINT_PREFIXES_PER_SET: usize = 64;
    let prefix_normalized = normalize_chord_prefix(prefix);
    let bindings_hash = documented_bindings_key(bindings);

    HINTS_CACHE.with(|cache| {
        if let Some(cached) = cache
            .borrow()
            .get(&bindings_hash)
            .and_then(|prefixes| prefixes.get(prefix_normalized.as_ref()))
        {
            return Rc::clone(cached);
        }

        let result: Rc<[KeybindingHint]> =
            build_keybinding_hints(bindings, prefix_normalized.as_ref()).into();
        let mut cache = cache.borrow_mut();
        let prefixes = cache.get_mut_or_insert_bounded(
            bindings_hash,
            MAX_HINT_BINDING_SETS,
            FifoMap::new,
        );
        prefixes.insert_bounded(
            prefix_normalized.into_owned(),
            Rc::clone(&result),
            MAX_HINT_PREFIXES_PER_SET,
        );
        result
    })
}

/// Build hints using GPUI's binding precedence: when the same completed chord
/// appears more than once, the later documented binding supplies its metadata.
fn build_keybinding_hints(bindings: &[DocumentedKeybinding], prefix: &str) -> Vec<KeybindingHint> {
    let mut hints: BTreeMap<String, KeybindingHint> = BTreeMap::new();
    // Split the already-normalized prefix once instead of re-splitting per binding.
    let expected_parts: Vec<&str> = prefix.split_whitespace().collect();

    for binding in bindings {
        let spec = binding.raw_key_spec.as_deref().unwrap_or(&binding.key);
        let mut parts = spec.split_whitespace();
        let mut prefix_matches = true;
        for expected in &expected_parts {
            let Some(actual) = parts.next() else {
                prefix_matches = false;
                break;
            };
            if normalize_chord_part(actual).as_ref() != *expected {
                prefix_matches = false;
                break;
            }
        }
        if !prefix_matches {
            continue;
        }

        let Some(next) = parts.next() else {
            if let Some(&last) = expected_parts.last() {
                let entry = hints
                    .entry(last.to_owned())
                    .or_insert_with(|| hint_from_binding(last, binding, true, false));
                entry.is_terminal = true;
                entry.description = Some(binding.description.clone());
                entry.category = binding.category.clone();
            }
            continue;
        };
        let completes_command = parts.next().is_none();
        let next_key = normalize_chord_part(next).into_owned();
        let entry = hints
            .entry(next_key)
            .or_insert_with(|| hint_from_binding(next, binding, completes_command, false));

        if completes_command {
            entry.is_terminal = true;
            entry.description = Some(binding.description.clone());
            entry.category = binding.category.clone();
        } else {
            entry.has_children = true;
        }
    }

    hints.into_values().collect()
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
            normalized.into_owned(),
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
            prefix_normalized.into_owned(),
            Rc::clone(&result),
        );
        result
    }
}

fn hint_from_binding(
    raw_key_spec: &str,
    binding: &DocumentedKeybinding,
    is_terminal: bool,
    has_children: bool,
) -> KeybindingHint {
    KeybindingHint {
        key: format_key_label(raw_key_spec).into_owned(),
        raw_key_spec: raw_key_spec.to_string(),
        description: is_terminal.then(|| binding.description.clone()),
        category: binding.category.clone(),
        is_terminal,
        has_children,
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

/// Word-prefix / acronym subsequence match in `haystack`: every character in
/// `needle` must either continue the prefix of the current word or start a
/// subsequent word (e.g. `"ocp"` or `"opcp"` matches `"open command palette"`),
/// avoiding false matches on random mid-word letters.
fn word_subsequence_span(haystack: &str, needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() {
        return None;
    }
    let hay_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let bytes = haystack.as_bytes();
    let is_word_start = |pos_idx: usize| -> bool {
        let byte_idx = hay_chars[pos_idx].0;
        byte_idx == 0 || !bytes[byte_idx - 1].is_ascii_alphanumeric()
    };

    fn match_from(
        hay_chars: &[(usize, char)],
        is_word_start: &dyn Fn(usize) -> bool,
        needle: &[char],
        hay_pos: usize,
        needle_idx: usize,
        prev_matched_pos: Option<usize>,
    ) -> Option<usize> {
        if needle_idx == needle.len() {
            return prev_matched_pos.map(|p| hay_chars[p].0);
        }
        let target = needle[needle_idx];
        for i in hay_pos..hay_chars.len() {
            if hay_chars[i].1 != target {
                continue;
            }
            let allowed = match prev_matched_pos {
                None => is_word_start(i),
                Some(prev) => i == prev + 1 || is_word_start(i),
            };
            if !allowed {
                continue;
            }
            if let Some(end_byte) =
                match_from(hay_chars, is_word_start, needle, i + 1, needle_idx + 1, Some(i))
            {
                return Some(end_byte);
            }
        }
        None
    }

    for start in 0..hay_chars.len() {
        if hay_chars[start].1 == needle_chars[0]
            && is_word_start(start)
            && let Some(end_byte) = match_from(
                &hay_chars,
                &is_word_start,
                &needle_chars,
                start + 1,
                1,
                Some(start),
            )
        {
            return Some(end_byte.saturating_sub(hay_chars[start].0));
        }
    }
    None
}

fn score_entry<'a>(
    entry: &CommandPaletteEntry,
    normalized: &str,
    tokens: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    let tokens: Vec<&'a str> = tokens.collect();
    let len_tiebreak = entry.description_lower.len().min(999);

    if tokens.iter().all(|token| entry.search_index.contains(token)) {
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
    for &token in &tokens {
        let span = word_subsequence_span(&entry.description_lower, token)?;
        total_span = total_span.saturating_add(span);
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
        assert_eq!(by_description[0].description.as_ref(), "Open command palette");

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
}
