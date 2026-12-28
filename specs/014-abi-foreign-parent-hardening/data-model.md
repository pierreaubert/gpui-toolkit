# Phase 1 data model: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `014-abi-foreign-parent-hardening`
* **Specification:** `specs/014-abi-foreign-parent-hardening/spec.md`

## Wait-free AU parameter observer queue and atomic table { #au-param-model }

`AuParameterTree` decouples real-time parameter writes from UI observer callbacks through a bounded lock-free sequence ring (`ParamObserverRing`) and an atomic overflow rescan bit:

```text
Audio / Automation Thread                     UI / Main Thread (request_frame / poll)
-----------------------------------------     ----------------------------------------
AuParameterTree::set_value(id, value)         AuParameterTree::poll_observers()
  1. guard = read_lookup() [wait-free]          1. if observer_count == 0:
  2. (stored, changed) =                           drain ring & clear dirty bits, ret 0
       param.set_with_changed(value)            2. pop id from ring (up to 256)
     [value_bits.swap(next, Release)]           3. if observer_overflow.swap(false):
  3. if !finite: return Ok(stored)                   scan lookup.sorted_by_id for dirty
  4. if changed: change_generation += 1         4. for each popped/scanned id:
  5. if observer_count > 0:                          if param.observer_dirty.swap(false):
       if !param.observer_dirty.swap(true):            val = param.get() [Ordering::Acquire]
         if !ring.try_push(id):                        snapshot observers under lock,
           observer_overflow.store(true)               drop lock, call observer(id, val)
```

| Type / field | Location | Concurrency guarantee | Purpose |
| :--- | :--- | :--- | :--- |
| `AuParameter::value_bits` (`AtomicU32`) | `crates/gpui-au/src/params.rs` | `Release` on `set_with_changed`, `Acquire` on `get` | Synchronizes-with `poll_observers()` even when bursts coalesce on an already-dirty parameter |
| `AuParameter::observer_dirty` (`AtomicBool`) | `crates/gpui-au/src/params.rs` | Wait-free `swap(true, AcqRel)` on audio thread | Coalesces bursts on one parameter id into one UI notification and ensures linearizable latest-value reads |
| `ParamObserverRing` (`256` slots of `(AtomicUsize seq, AtomicU32 id)`) | `crates/gpui-au/src/params.rs` | Bounded `try_push` (at most 8 CAS attempts, zero heap allocs) | Delivers exact dirty parameter IDs in `O(1)` without scanning the full parameter tree |
| `AuParameterTree::observer_overflow` (`AtomicBool`) | `crates/gpui-au/src/params.rs` | `store(true, Release)` / `swap(false, AcqRel)` | Lossless fallback if `>256` distinct parameters dirty before one UI tick or on extreme CAS contention |
| `ParamTreePage` (`[ParamTreeSlot; 256]` + `next: AtomicPtr<ParamTreePage>`) | `crates/gpui-au/src/ffi.rs` | `Acquire` traversal + Dekker `SeqCst` active-reader hazard guard + `ParamTreeTable::Drop` | Eliminates the `>256` instance `Mutex<HashMap>` fallback in `ParamTreeTable::get` and reclaims slabs on drop |

## Window-partitioned macOS platform-view stores { #macos-platform-view-model }

`crates/gpui-macos-platform-view` partitions both recorded frames and native view handles by `FrameScopeKey`:

| Store / type | Prior key | Partitioned key | Teardown behavior |
| :--- | :--- | :--- | :--- |
| `FRAMES` (`Mutex<BTreeMap<...>>`) | `SharedString` | `(FrameScopeKey, SharedString)` | `clear_window(window_id)` and `cx.on_window_closed` drop only entries matching `FrameScopeKey::Window(window_id.as_u64())` |
| `REGISTRY` (`RefCell<BTreeMap<...>>`) | `String` | `(FrameScopeKey, String)` | `unregister_view_for_window` and `cx.on_window_closed` drop window entries without affecting sibling windows |
| `LAST_APPLIED_SNAPSHOT` (`RefCell<HashMap<...>>`) | Single `Cell<Option<(u64, u32, isize)>>` | `HashMap<u64, (u64, u32, isize)>` keyed by `WindowId::as_u64()` | Alternating 120 Hz ticks across Window A and Window B keep separate cache entries |
| `MacPlatformViewFrame` & `SnapshotJsonEntry` | `{ id, frame, z_index, visible, scale_factor }` | Adds `window_id: Option<u64>` | Serializes `window_id` (`u64` or `null` for unpartitioned callers) in JSON C ABI |

Resolution order in `apply_snapshot(window: &Window)`:

1. Derive `wid = window.window_handle().window_id()`.
2. Short-circuit in `O(1)` when `LAST_APPLIED_SNAPSHOT[wid.as_u64()] == (frames_revision(), height.to_bits(), ns_window_number)`.
3. Iterate only frames recorded under `FrameScopeKey::Window(wid.as_u64())`.
4. Resolve `ViewHandle` from `registered_view_for_window(wid, &frame.id)` first, falling back to `registered_view(&frame.id)` only when `view_belongs_to_window(view, window)` holds on macOS (or off-macOS stubs).

## Browser foreign-canvas async provider lifecycle { #web-provider-model }

```text
create_editor_with(canvas_id, label, build_root_view)
  -> create_editor_inner(canvas_id, label, None) [sync, returns editor_id: u32 or 0]
  -> spawn_local async boot:
       1. verify editor_live(editor_id)
       2. await init_web_graphics(&canvas, preference)
            [WebGpu / WebGl via gpui_wgpu::WgpuContext::new_web, zero device.poll]
       3. verify editor_live(editor_id) [if destroyed while awaiting, drop surface & return]
       4. WgpuRenderer::new_from_surface(&context, surface, config)
       5. WebForeignPlatform + Application::with_platform(platform).run(open_window)
            [WebForeignWindow::window_handle() -> Err(HandleError::Unavailable);
             display_handle() -> Ok(DisplayHandle::web());
             frame_waker() invalidates scheduler and calls host::schedule_frame(editor_id)]
       6. set_renderer(editor_id, GpuiWebForeignRenderer { _app_cell: app.clone_app_cell(), ... })
            -> replays last_observed_size, invalidates scheduler, schedules rAF

WebForeignEditor hidden <input> listeners:
  - keydown / keyup (Ctrl+V / Cmd+V returns early before prevent_default so browser fires 'paste')
  - compositionupdate -> CompositionOp::SetMarked(data)
  - compositionend    -> CompositionOp::Commit(data)
  - paste             -> event.prevent_default() + clipboardData("text/plain") -> CompositionOp::Commit(text)
  - focus / blur      -> active TransitionCell
```
