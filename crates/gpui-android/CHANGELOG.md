# Unreleased

# 0.11.2

## Fixed

- Restored compilation against the pinned GPUI release: implemented the
  new `Platform`/`PlatformWindow`/`PlatformDisplay` items (displays and
  sleep/wake hooks, `prevent_idle_sleep`, window visibility, display
  `refresh_interval`), the new `restart`/`on_quit` signatures,
  `RequestFrameOptions` field, atlas key by value, and refreshed stale
  unit tests (key names, `dispatcher()`, `gpu_specs()`).
- Text glyphs survive surface recreation (HOME/resume): the renderer is
  retained across `term_window` and recovered onto the new surface, so
  the sprite atlas GPUI captured at window creation stays the one the
  renderer draws with; a forced resize repaint re-rasterizes text.
- Kept lift-off `(last_x, last_y)` coordinates anchored during momentum
  fling so `ScrollWheelEvent` stays over the scroll container, added >45ms
  hold reset, exponential timestamp weighting, and fixed `last_time`
  ordering in `momentum.rs`.
- Woke the main thread in `enqueue_ime_event` and probed GPUI with
  `MouseDown`/`MouseMove` (`AndroidTouchGesture::Dragging`) before
  transitioning `Pending -> Scrolling` so sliders and knobs remain
  draggable.

## Performance

- Replaced `Vec<DelayedTask>` sort/shift with a min-heap
  (`BinaryHeap<Reverse<DelayedTask>>`) and coalesced `wake_pipe()` writes
  via `AtomicBool` in `dispatcher.rs`.
- Skipped `retain_reachable_nodes` in `accessibility.rs` when no child
  list shrank and the root was unchanged.

# 0.11.1

## Added

- `PlatformWindow::schedule_frame` is implemented: GPUI one-shot frame
  demand (`on_next_frame`, dirtying refreshes) now wakes the event-loop
  poll instead of stalling until unrelated input arrives.
- Thermal slowdown: `AndroidWindow::set_thermal_status` plus
  `Java_dev_gpui_mobile_GpuiActivity_nativeSetThermalStatus` slow the
  frame-pump cadence as the PowerManager thermal level rises.

## Changed

- Callback `Box<dyn FnMut>` transmutes are replaced by one
  main-thread-confined wrapper whose invocation asserts the event-loop
  thread in every build profile.
- Foreign-editor JNI exports run inside `ffi_boundary`, and editor ids
  are allocated checked (never wrapping).

# 0.11.0

# 0.11.0

## Added

- Added the Android `Surface` foreign-parent binding (keyed editors, `Sync`
  core policies, JNI entries, surface re-attach) plus the `GpuiForeign.java`
  host sample.

# 0.10.6

## Added

- Split Android event handling into a tested `event_stages` module and added
  a `packages` module with deep-link and media stubs.
- Cached JNI class lookups and coalesced input events to cut per-event work.

## 0.9.5 - 2026-08-23

### Performance

- Retained Android keyboard-character-map state and reduced dispatcher and platform hot-path churn.

## Fixed

- Removed unsound `Send` transmutes from platform callbacks. Non-`Send`
  callbacks now remain on their owner thread, while off-thread quit requests
  are queued for delivery by the Android event loop.

# 0.9.3

## New

- Added native Android clipboard integration through `ClipboardManager`.
- Added Android Keystore-backed AES-GCM credential storage with a username
  index for enumerating saved credentials.
- Added complete IME bridging for committed and composing text, composition
  clearing, and backward deletion through the canonical `GpuiActivity`.
- Added an AccessKit-backed virtual accessibility provider for TalkBack.
- Added an initial Android GPUI platform backend scaffold, adapted from
  `itsbalamurali/gpui-mobile`, with NativeActivity lifecycle wiring, Android
  window/input modules, and wgpu/Vulkan surface plumbing.

## Fixed

- Added Android target and Java host compilation coverage to CI.
- Handle NativeActivity launches where a native window is already available
  before a fresh `InitWindow` event reaches the event loop, and mark Android
  windows active after surface initialization.
- Improve Android renderer startup diagnostics for emulator GPU stacks that
  only expose GLES without the storage-buffer limits required by GPUI.
- Resolve GPUI's `.SystemUI` virtual font family through the configured Android
  system fallback so Android themes can use the same system font alias as iOS.
