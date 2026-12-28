/// Simplified bidi metadata helper, ported from chenglou/pretext which was
/// forked from pdf.js via Sebastian's text-layout. Classifies characters into
/// bidi types, computes embedding levels, and maps them onto prepared segments.
use std::cell::RefCell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
#[allow(clippy::upper_case_acronyms)]
enum BidiType {
    L,
    R,
    AL,
    AN,
    EN,
    ET,
    CS,
    ON,
    BN,
    B,
    S,
    WS,
    NSM,
}

use BidiType::{AL, AN, B, BN, CS, EN, ET, L, NSM, ON, R, S, WS};

#[rustfmt::skip]
static BASE_TYPES: [BidiType; 256] = [
    BN, BN, BN, BN, BN, BN, BN, BN, BN, S,  B,  S,  WS,
    B,  BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN,
    BN, BN, B,  B,  B,  S,  WS, ON, ON, ET, ET, ET, ON,
    ON, ON, ON, ON, ON, CS, ON, CS, ON, EN, EN, EN,
    EN, EN, EN, EN, EN, EN, EN, ON, ON, ON, ON, ON,
    ON, ON, L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  ON, ON,
    ON, ON, ON, ON, L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  ON, ON, ON, ON, BN, BN, BN, BN, BN, BN, B,  BN,
    BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN,
    BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN,
    BN, CS, ON, ET, ET, ET, ET, ON, ON, ON, ON, L,  ON,
    ON, ON, ON, ON, ET, ET, EN, EN, ON, L,  ON, ON, ON,
    EN, L,  ON, ON, ON, ON, ON, L,  L,  L,  L,  L,  L,  L,
    L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  ON, L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,  L,
    L,  L,  L,  ON, L,  L,  L,  L,  L,  L,  L,  L,
];

#[rustfmt::skip]
static ARABIC_TYPES: [BidiType; 256] = [
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    CS, AL, ON, ON, NSM,NSM,NSM,NSM,NSM,NSM,AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, NSM,NSM,NSM,NSM,NSM,NSM,NSM,
    NSM,NSM,NSM,NSM,NSM,NSM,NSM,AL, AL, AL, AL,
    AL, AL, AL, AN, AN, AN, AN, AN, AN, AN, AN, AN,
    AN, ET, AN, AN, AL, AL, AL, NSM,AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, NSM,NSM,NSM,NSM,NSM,NSM,NSM,NSM,NSM,NSM,
    NSM,NSM,NSM,NSM,NSM,NSM,NSM,NSM,NSM,ON, NSM,
    NSM,NSM,NSM,AL, AL, AL, AL, AL, AL, AL, AL, AL,
    AL, AL, AL, AL, AL, AL, AL, AL, AL,
];

const MAX_BIDI_SCRATCH_BYTES: usize = 64 * 1024;

fn trim_bidi_vec<T>(vec: &mut Vec<T>) {
    let max_cap = MAX_BIDI_SCRATCH_BYTES / std::mem::size_of::<T>().max(1);
    if vec.capacity() > max_cap {
        vec.clear();
        vec.shrink_to(max_cap);
    }
}

type ParagraphLevels = Vec<(usize, i8)>;
type BidiCacheEntry = (String, ParagraphLevels, Vec<i8>);

thread_local! {
    /// Reusable scratch buffer for byte offsets of each character start.
    static BIDI_CHAR_STARTS_SCRATCH: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// Single-entry cache for `(normalized, paragraph_byte_levels, levels)`.
    static BIDI_LEVELS_CACHE: RefCell<Option<BidiCacheEntry>> = const { RefCell::new(None) };
}

fn classify_char(code: u32) -> BidiType {
    if code <= 0x00FF {
        BASE_TYPES[code as usize]
    } else if (0x0590..=0x05F4).contains(&code) || (0xFB1D..=0xFB4F).contains(&code) {
        R
    } else if (0x0600..=0x06FF).contains(&code) {
        ARABIC_TYPES[(code & 0xFF) as usize]
    } else if (0x0700..=0x08FF).contains(&code)
        || (0xFB50..=0xFDFF).contains(&code)
        || (0xFE70..=0xFEFC).contains(&code)
        || (0x1EE00..=0x1EEFF).contains(&code)
    {
        AL
    } else if code == 0x200E || code == 0x202A || code == 0x202D {
        L
    } else if code == 0x200F || code == 0x202B || code == 0x202E {
        R
    } else if code == 0x202C || (0x2066..=0x2069).contains(&code) {
        BN
    } else {
        L
    }
}

/// Compute per-paragraph base levels (`(byte_start, level)`) and per-character
/// bidi embedding levels.
///
/// Uses the Unicode Bidirectional Algorithm, including explicit embeddings,
/// isolates, neutral resolution, and the standard first-strong paragraph rule.
///
/// Returns `None` if the text contains no strongly directional characters,
/// indicating uniform LTR.
fn compute_bidi_levels_with_paragraphs(s: &str) -> Option<(ParagraphLevels, Vec<i8>)> {
    if s.is_ascii() {
        return None;
    }

    let has_rtl = s
        .chars()
        .any(|ch| matches!(classify_char(ch as u32), R | AL | AN));
    if !has_rtl {
        return None;
    }

    let bidi = unicode_bidi::BidiInfo::new(s, None);
    let paragraphs: Vec<(usize, i8)> = if bidi.paragraphs.is_empty() {
        vec![(0, 0)]
    } else {
        bidi.paragraphs
            .iter()
            .map(|para| (para.range.start, para.level.number() as i8))
            .collect()
    };
    let levels = s
        .char_indices()
        .map(|(byte_index, _)| bidi.levels[byte_index].number() as i8)
        .collect();
    Some((paragraphs, levels))
}

#[cfg(test)]
fn compute_bidi_levels(s: &str) -> Option<Vec<i8>> {
    compute_bidi_levels_with_paragraphs(s).map(|(_, levels)| levels)
}

/// Compute per-paragraph `(byte_start, level)` pairs and per-segment bidi
/// levels from the full text and segment start offsets.
///
/// Returns `None` if the text contains no strongly directional characters,
/// in which case all segments are implicitly LTR (level 0).
pub(crate) fn compute_segment_levels_with_paragraphs(
    normalized: &str,
    seg_starts: &[usize],
) -> Option<(ParagraphLevels, Vec<i8>)> {
    if normalized.is_ascii() {
        return None;
    }

    let (paragraphs, bidi_levels) = BIDI_LEVELS_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((ref cached_text, ref cached_paras, ref levels)) = *cache
            && cached_text == normalized
        {
            return Some((cached_paras.clone(), levels.clone()));
        }
        let (paragraphs, levels) = compute_bidi_levels_with_paragraphs(normalized)?;
        let cache_bytes = normalized
            .len()
            .saturating_add(levels.len())
            .saturating_add(paragraphs.len().saturating_mul(std::mem::size_of::<(usize, i8)>()));
        if cache_bytes <= MAX_BIDI_SCRATCH_BYTES {
            *cache = Some((normalized.to_string(), paragraphs.clone(), levels.clone()));
        } else {
            *cache = None;
        }
        Some((paragraphs, levels))
    })?;

    let default_base = paragraphs.first().map_or(0, |&(_, level)| level);

    // seg_starts are byte offsets; bidi_levels are indexed by char position.
    // Use a compact list of char-start byte offsets and binary search instead of
    // a dense byte→char map.
    BIDI_CHAR_STARTS_SCRATCH.with(|starts_scratch| {
        let mut char_starts = starts_scratch.borrow_mut();
        char_starts.clear();
        char_starts.extend(normalized.char_indices().map(|(i, _)| i));

        let seg_levels: Vec<i8> = seg_starts
            .iter()
            .map(|&start| {
                let char_idx = byte_offset_to_char_index(start, &char_starts);
                bidi_levels.get(char_idx).copied().unwrap_or(default_base)
            })
            .collect();

        trim_bidi_vec(&mut char_starts);
        Some((paragraphs, seg_levels))
    })
}

/// Compute per-segment bidi levels from the full text and segment start offsets.
///
/// Returns `None` if the text contains no strongly directional characters,
/// in which case all segments are implicitly LTR (level 0).
pub fn compute_segment_levels(normalized: &str, seg_starts: &[usize]) -> Option<Vec<i8>> {
    compute_segment_levels_with_paragraphs(normalized, seg_starts).map(|(_, levels)| levels)
}

/// Reorder items in-place into visual left-to-right order using Unicode
/// Bidirectional Algorithm Rule L2.
pub fn reorder_visual_runs_by_level<T>(
    items: &mut [T],
    mut level_of: impl FnMut(&T) -> i8,
) {
    if items.len() <= 1 {
        return;
    }
    let mut max_level = 0_i8;
    let mut min_odd = i8::MAX;
    for item in items.iter() {
        let level = level_of(item);
        if level > max_level {
            max_level = level;
        }
        if level > 0 && level % 2 != 0 && level < min_odd {
            min_odd = level;
        }
    }
    if max_level == 0 || min_odd > max_level {
        return;
    }
    let mut target = max_level;
    while target >= min_odd {
        let mut i = 0;
        while i < items.len() {
            if level_of(&items[i]) >= target {
                let start = i;
                while i < items.len() && level_of(&items[i]) >= target {
                    i += 1;
                }
                items[start..i].reverse();
            } else {
                i += 1;
            }
        }
        target -= 1;
    }
}

fn byte_offset_to_char_index(byte_offset: usize, char_starts: &[usize]) -> usize {
    if char_starts.is_empty() || byte_offset == 0 {
        return 0;
    }
    match char_starts.binary_search(&byte_offset) {
        Ok(idx) => idx,
        Err(0) => 0,
        Err(idx) => idx - 1,
    }
}

#[cfg(test)]
fn bidi_char_starts_scratch_capacity() -> usize {
    BIDI_CHAR_STARTS_SCRATCH.with(|s| s.borrow().capacity())
}

#[cfg(test)]
mod tests;
