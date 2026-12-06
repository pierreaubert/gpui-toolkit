# Unreleased

# 0.11.1

## Fixed

- Normalized modifier casing in `keybinding_hints` (`"Ctrl+K"` matches
  `"ctrl+k"` while preserving bare `"G"` vs. `"g"`), fixed minus-key
  splitting (`"ctrl--"` -> `"Ctrl+-"`), honored `context` in
  `apply_user_overrides`, and separated `score_entry` rank tiers with a
  word-subsequence fuzzy tier.

## Performance

- Switched `CommandPaletteEntry` fields to `Rc<str>`, removed duplicate
  TLS caching in `KeybindingRegistry`, replaced `HashMap::keys().next()`
  eviction with deterministic `FifoMap`, and replaced `Vec` cloning in
  `keybinding_hints_cached` with zero-allocation pointer + FNV-1a hashing.

# 0.11.0

# 0.10.7 - 2026-10-09

## New

- Added an opaque VSCode-style `when`-clause `context` on `DocumentedKeybinding`
  (`with_context` / `normalized_context`); conflict detection groups by key and
  context, and command-palette search indexes the context text.
- Added `keybindings.json`-style user overrides: `parse_user_overrides`,
  `serialize_user_overrides`, and description-matched `apply_user_overrides`.

## Performance

- `CommandPaletteEntry` lowercases each field once into `Rc<str>` instead of
  twice into `String`, and clones share the lowered buffers.
- Uncached/cached palette search share one matching implementation; per-preset
  query caches evict a single entry instead of clearing all entries at the cap.
- Chord-prefix parsing splits the prefix once per call instead of per binding.

# 0.9.6 - 2026-08-23

## Performance

- Bounded key-discovery cache growth and reduced keybinding lookup/hash hot-path work.

# 0.7.3

## Maintenance

- Version bump; no user-facing changes.

# 0.6.0

## New

- Added a markdown editor as a demo for gpui-toolkit
