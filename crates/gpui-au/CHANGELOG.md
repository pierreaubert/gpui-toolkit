# Unreleased

# 0.11.2

## Fixed

- Replaced single-slot `AU_WINDOW` TLS with multi-instance `EditorHandle`
  slot isolation and stored `Arc<AuParameterTree>` directly on `AuContext`
  so multiple AUv3 instances stay isolated and audio/automation threads
  never touch `!Send` `AuWindow`.
- Replaced `AuParameterTree` mutex reads with lock-free
  `AtomicPtr<ParamLookup>` storage and snapshotted observer `Arc`s into a
  `SmallVec` before releasing `observers.lock()` to eliminate reentrant
  `observe`/`remove_observer` deadlocks.
- Rounded bounds (`round() as i32`) and guarded non-finite dimensions in
  `au_window.rs`.

## Performance

- Added bidirectional $O(N)$ `StringIndexConverter`, read-lock hit path
  on `AuTextSystem`, 2-generation `LayoutCache` / `TwoGenCache`, and
  bounded per-window $O(1)$ LRU `FallbackAtlas`.

# 0.11.1

## Changed

- All `gpui_au_*` exports are now `unsafe extern "C"` with documented
  pointer/thread contracts, and every body runs inside `ffi_boundary`
  so guest panics cannot unwind across the C boundary.
- The window slot is leased: destroying the context during an active
  callback defers the `AuContext` drop until the callback returns, so
  reentrant host teardown cannot free the window under a live borrow.
  Foreign threads resolve to "no window" in release builds too.

# 0.11.0

# 0.11.0

## Added

- Rebased onto the shared `gpui-foreign-parent` core: single-key editor
  registry, shared frame throttle / resize debounce / callback slots.
- Added `gpui_au_create_with` for guest content injection; the C entry now
  renders a neutral placeholder and the demo root view moved to
  `examples/demo_root_view.rs`.

# 0.10.10

## Added

- Added a `params` bridge module with lazy wgpu initialization and new FFI
  entries (plus `gpui_au.h` declarations) for host parameter exchange.
- Cleaned up `NSLog` hygiene and added renderer safety counters.

## Refactored

- Normalized formatting across FFI, params, and window modules; no behavior
  change.

## 0.9.8 - 2026-08-23

### Performance

- Reused caller-owned glyph-layout buffers in the Audio Unit text system to reduce realtime UI allocation and lock contention.

# 0.9.7

## New

- Added key-down and key-up FFI entry points for forwarding AppKit keyboard
  events into embedded GPUI views.
- Added FFI entry points for UTF-8 text commits, marked-text updates,
  composition clearing, and backward deletion.
- Added the public C integration header at `include/gpui_au.h` and documented
  the corresponding Swift/AppKit host wiring.
- Added a dedicated Audio Unit build and test lane to CI.

# 0.7.5

## Performance

- Added a shaped-line layout cache to `AuTextSystemState`, keyed by text, font
  size, and run hash, so repeated layout calls reuse shaped `LineLayout`
  results.

# 0.6.3

## New

- Started to migrate to new design/builder pattern

## Fixes

- Refactoring: fixed remaining tests, all green

## Changes

- Started the fully automated UI generation for plugins
- Road the working AU plugins
- Continue to work on AU plugins (still not working)
- Next step of UI implementation for plugins
