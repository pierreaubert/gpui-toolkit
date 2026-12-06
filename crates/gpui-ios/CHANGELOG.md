# Unreleased

# 0.11.2

## Fixed

- Replaced `Cell<Option<Uuid>>` on `IosDisplay` with `OnceLock<Uuid>` for
  `Sync` soundness.
- Replaced `UnsafeCell<Vec<*const IosWindow>>` window registry with
  `parking_lot::Mutex<SmallVec<[usize; 4]>>` snapshotting window addresses
  before dispatching callbacks, and guarded off-main-thread UIKit calls in
  `set_accessibility_snapshot` via `pthread_main_np() != 0`.
- Fixed glyph `raster_bounds` width padding to `2 * pad`, set
  `click_count: 0` on horizontal-scroll touch cancellation, and fixed
  `VelocityTracker` >45ms hold reset, exponential timestamp weighting, and
  `last_time` ordering.

## Performance

- Flattened `IosAccessibilitySnapshot` in $O(N)$ via `shallow_clone`,
  added $O(1)$ ASCII fast path + backward char stepping in
  `StringIndexConverter`, switched `IosTextSystem` cache hits to
  `RwLock::read()`, replaced `.clear()` cliffs with 2-generation
  `LayoutCache` / `TwoGenCache`, upgraded `FallbackAtlas` to an $O(1)$
  intrusive arena LRU, cached `GPUI_IOS_INPUT_DIAG` in `OnceLock`, and
  gated signpost `format!` behind `AtomicBool`.

# 0.11.1

## Added

- Real thermal state: `Platform::thermal_state` reads
  `NSProcessInfo.thermalState`, and `gpui_ios_notify_thermal_state_changed`
  / `gpui_ios_thermal_state` FFI let Swift hosts forward
  `NSProcessInfoThermalStateDidChange` to the GPUI callback.

## Changed

- Foreign-parent editors use leased window slots: destroy closes the
  slot immediately but defers the context drop until active
  callbacks return. All `gpui_ios_foreign_*` exports are `unsafe`
  with documented contracts and run inside `ffi_boundary`; editor
  ids are allocated checked (never wrapping).

# 0.11.0

# 0.11.0

## Added

- Added the iOS AUv3 `UIView` foreign-parent binding
  (`IosWindow::new_in_parent_view`, `gpui_ios_foreign_*` FFI, synchronous
  `run`, pending-parent routing) against the shared core; touch and
  keyboard route through the shared view classes.

# 0.10.14

## Added

- Split iOS window internals into `touch` and `renderer` modules with full
  accessibility support, and added `haptics`, `local_auth`, and
  `notifications` modules plus a momentum bench.
- Capped the fallback atlas tile cache with LRU eviction (`MAX_TILES`),
  verified via the sim-target build and device-lane tests.

## 0.9.12 - 2026-08-23

### Performance

- Reused glyph-layout buffers in the iOS text system and coalesced redundant frame requests.

# 0.9.11

## New

- Added a `UITextView`-backed, complete `UITextInput` path for committed and
  marked text, including composition updates and UTF-16-safe selection
  clamping.
- Added `UIDocumentPicker` support for opening one or many files, selecting
  folders, and saving files.
- Added tvOS focus-key mapping and dedicated iOS and tvOS target checks in CI.

## Fixes

- Serialized document picker requests, propagated picker errors, cleaned up
  temporary export files, and generated safe export filenames.
- Removed warnings from supported iOS and tvOS target builds.
- Restored the iOS backend to the legacy `UIWindow` `initWithFrame` path after
  the attempted `UIScene` migration produced a black showcase screen.
- Added iPad pointer and Simulator wheel-scroll handling through an indirect
  scroll pan recognizer, including frame requests for wheel, touch, and
  momentum scroll updates.
- Improved one-finger direct-touch scrolling so vertical drags dispatch GPUI
  scroll-wheel events without accidentally activating menu rows or buttons.
- Filtered modifier-only hardware key presses so iOS no longer reports
  `unknown-e3` style key events for pure modifier changes.

# 0.7.6

## Maintenance

- Version bump; no user-facing changes.

# 0.6.2

## Fixes

- **safe_area_insets**: doc comment now matches the actual return tuple
  order — `(top, left, bottom, right)`, matching `UIEdgeInsets` field
  order. Code behavior unchanged; only the documentation was stale.

# 0.6.1

## New

- Added a markdown editor as a demo for gpui-toolkit
- Started to migrate to new design/builder pattern
- Merged a long list of new features into the apps (wired new engine, update of config files, export filters to new applications)
- Ios: added support for svg icons, added settings in menu, can now move the IIR in the EQ plugin

## Fixes

- Did a round of test fixing

## Changes

- More or less working version on iOS
