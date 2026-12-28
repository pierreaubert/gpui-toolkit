# Specification: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Status:** Draft
* **Partition / branch:** `012-retained-state-aria-parity`
* **Owning crates:** `crates/gpui-ui-kit`, `crates/gpui-audio-kit`, `crates/gpui-d3rs`, `crates/gpui-px`, `crates/gpui-scene3d`, `crates/gpui-miniapp`, `crates/gpui-showcase`, `crates/gpui-component-lab`, `crates/gpui-scaffolder`

## Scope and architectural role { #scope-and-role }

Feature `012` resolves the Track 2 runtime state, accessibility lifecycle, acoustic chart export, and custom shader colormap gaps across Partitions `004`, `005`, and `006` of the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace (`SPECS.md` v1.4.0). It covers UI-kit and audio-kit widget state persistence, runtime Accessible Rich Internet Applications ([ARIA](#glossary-aria)) tree sweeps, `gpui-px::acoustics` export and metadata parity, and custom lookup-table ([LUT](#glossary-lut)) color mapping in retained mesh Graphics Processing Unit ([GPU](#glossary-gpu)) pipelines.

Four verified defects are in scope:

1. **Unscoped `thread_local!` widget state maps (`004` `GAP-001`, `006` `GAP-006`):** Although `Table`, `TreeView`, `FocusGroup`, `FocusTrap`, `Slider`, `Checkbox`, `Dialog`, `Tabs`, `List`, `CommandPalette`, and `TextEditor` already persist state via `window.use_keyed_state`, 14 `gpui-ui-kit` modules (`input.rs`, `number_input.rs`, `select.rs`, `scroll_area.rs`, `button.rs`, `icon_button.rs`, `radio_group.rs`, `accordion.rs`, `drag_list.rs`, `split_pane.rs`, `resizable.rs`, `swipe_panel.rs`, `visually_hidden.rs`, `interaction.rs`), 2 `gpui-audio-kit` modules (`potentiometer.rs`, `vertical_slider.rs`, plus `volume_knob.rs` drag-key calls), and `gpui-scene3d/src/element.rs` (`UNKEYED_WINDOWS`) still store per-element or per-window state in `thread_local!` maps that lack `WindowId` isolation or window-close cleanup.
2. **Uncalled `AccessibilityTree` frame and entity sweeps (`004` `GAP-003`):** `AccessibilityTree` implements `begin_frame`, `end_frame`, `register_for_entity`, and `clear_entity` in `crates/gpui-ui-kit/src/accessibility.rs`, yet zero production views or shell hosts invoke them, allowing unmounted nodes to remain in the tree until the 4,096-node eviction cap triggers.
3. **Missing `to_svg()` and `accessibility_summary()` on `gpui-px::acoustics` (`005` `GAP-004`):** All 13 core `gpui-px` charts and 22 `express::*` builders expose `to_svg()`, `to_svg_with_options()`, and `accessibility_summary()`, whereas the 6 `acoustics::*` builders (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram`) omit both capabilities.
4. **`ColorScale::Custom(_)` fallback on GPU mesh shaders:** `ColorScale::to_colormap_index()` maps `ColorScale::Custom(_)` to `0` (`Viridis`), `gpui-px::mesh_plot` populates `MeshColorConfig` using only `colormap: u32`, and the 2D/3D WebGPU Shading Language ([WGSL](#glossary-wgsl)), Metal Shading Language ([MSL](#glossary-msl)), and Central Processing Unit ([CPU](#glossary-cpu)) offscreen mesh rasterizers lack a 256-entry custom LUT path.

Track 3 Python host decoupling and `python-surface.toml` classification (`specs/013-*`) and Track 4 Swift/C Application Binary Interface ([ABI](#glossary-abi)) or browser foreign-canvas work (`specs/014-*`) are explicitly out of scope.

## Developer and consumer scenarios { #scenarios }

### Scenario 1: Multi-window widget state isolation via window-scoped keyed state (Priority: P1) { #scenario-1 }

An application opens two windows that render widgets with identical `ElementId` values (such as `"gain"`, `"search"`, `"panel"`, or unkeyed `SceneElement`s), interacts with controls in one window, and closes the second window without cross-window state bleed or stale memory retention.

- **Priority rationale:** Shared bare `ElementId` keys in `thread_local!` maps violate `CONST-02` by colliding across concurrent windows and retaining entries after window teardown.
- **Independent test:** Multi-window unit and visual tests in `crates/gpui-ui-kit`, `crates/gpui-audio-kit`, and `crates/gpui-scene3d` verifying independent focus, edit, scroll, drag, resize, and cleanup on window close.
- **Acceptance criteria:**
  1. **Given** two windows each rendering `Input`, `NumberInput`, `Select`, `ScrollArea`, `Button`, `IconButton`, `RadioGroup`, `Accordion`, `DragList`, `SplitPane`, `Resizable`, `SwipePanel`, `VisuallyHidden`, `Potentiometer`, `VerticalSlider`, or `VolumeKnob` with identical `ElementId` values, **When** a user focuses, types, scrolls, opens a popup, or drags in window A, **Then** window B keeps its own independent focus handle, edit buffer, scroll offset, popup state, and drag state.
  2. **Given** direct callers of non-window builder methods (`build()`, `build_with_theme()`), `Button::focus_handle_for(id, cx)`, `store_drag_state`, `cleanup_input_state`, `cleanup_stale_input_states`, `clear_all_input_states`, `input_state_count`, `is_input_editing`, `cleanup_number_input_state`, and `is_number_input_editing`, **When** invoked from existing tests and consumers, **Then** all existing signatures and semantics remain intact while `RenderOnce::render` paths use `window.use_keyed_state` and window-scoped drag keys.
  3. **Given** unkeyed `SceneElement` instances painted inside a window that subsequently closes, **When** the window closes, **Then** `UNKEYED_WINDOWS` drops the closed `WindowId` entry so `unkeyed_window_count()` returns to zero and cached `RenderImage` allocations are released.

### Scenario 2: Active `AccessibilityTree` frame and entity lifecycle hooks (Priority: P1) { #scenario-2 }

A `gpui-miniapp` application, `gpui-showcase`, `gpui-component-lab`, `gpui-scaffolder` template, or `gpui-ui-kit` retained entity (`InputEntity`, `NumberInputEntity`, `TabsEntity`, `SwipePanelEntity`) mounts, updates, switches tabs, or unmounts controls, and `AccessibilityTree` reflects only live mounted nodes without breaking `gpui-fast` retained layout caching.

- **Priority rationale:** Unswept nodes confuse screen-reader bridge snapshots (`to_bridge_snapshot()`) when views navigate or widgets unmount, while naive full-tree clears would drop cached `gpui-fast` child view nodes.
- **Independent test:** `AccessibilityTree` entity-scope, release-cleanup, and `MiniAppShell` frame-sweep tests plus `gpui-showcase` retention-stats checks.
- **Acceptance criteria:**
  1. **Given** `AccessibilityExt` on `gpui::App`, **When** a host frame or retained entity render executes, **Then** callers can drive `begin_accessibility_frame`, `end_accessibility_frame`, `begin_entity_accessibility_frame`, `end_entity_accessibility_frame`, `register_accessible_for_entity`, and `clear_accessible_entity`.
  2. **Given** a `MiniAppShell`, `Showcase`, `ComponentLab`, `gpui-scaffolder` root view, or stateful UI-kit entity (`InputEntity`, `NumberInputEntity`, `TabsEntity`, `SwipePanelEntity`) whose mounted children change or whose entity is released, **When** the view re-renders or drops, **Then** unmounted nodes in that entity partition are removed while sibling unchanged `gpui-fast` retained entities retain their accessibility nodes and zero extra `global_mut::<AccessibilityTree>()` writes occur on steady-state no-op frames.

### Scenario 3: Deterministic `to_svg()` and `accessibility_summary()` on `gpui-px::acoustics` (Priority: P2) { #scenario-3 }

An acoustics engineer or automated documentation pipeline calls `to_svg()`, `to_svg_with_options(...)`, and `accessibility_summary()` on any of the 6 `gpui_px::acoustics` builders (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram`) without spawning a GPUI window.

- **Priority rationale:** Achieves `GAP-004` export and ARIA metadata parity across all 41 `gpui-px` chart builders (13 core, 22 express, and 6 acoustics).
- **Independent test:** Unit tests in `crates/gpui-px` exercising `to_svg()`, `to_svg_with_options()`, error validation, and `accessibility_summary().to_bridge_snapshot(...)` on all 6 acoustics builders.
- **Acceptance criteria:**
  1. **Given** valid inputs for any of the 6 `acoustics` builders, **When** calling `to_svg()` or `to_svg_with_options(options)`, **Then** each builder returns deterministic, well-formed Scalable Vector Graphics ([SVG](#glossary-svg)) markup containing expected axes, data geometry, and titles or labels (`BodePlot` stacks 3 sub-plots and `MultiTierOverlay` stacks 2 sub-plots inside one root `<svg>`).
  2. **Given** invalid inputs (empty slices, mismatched lengths, non-positive log frequencies, or non-positive viewport dimensions), **When** calling `to_svg()` or `to_svg_with_options(options)`, **Then** each builder returns a typed `ChartError` without panicking.
  3. **Given** any of the 6 `acoustics` builders, **When** calling `accessibility_summary()`, **Then** it returns a `ChartAccessibilitySummary` with finite domain ranges, `ScaleType`, datum count, series labels, and a non-empty description convertible to `AccessibilityBridgeSnapshot` with `AriaRole::Img`.

### Scenario 4: `ColorScale::Custom(_)` and full LUT support on GPU mesh shaders (Priority: P2) { #scenario-4 }

A user renders a 2D or 3D `MeshPlot` configured with `ColorScale::Custom(...)` (or any `ColorScale` variant other than `Viridis`, `Plasma`, and `Inferno`, including `Turbo`, `Magma`, `Cividis`, `YlGnBu`, `RdBu`, `Spectral`, and `Sinebow`) across `wgpu`, `Metal`, and offscreen software backends and observes colors matching the selected ramp rather than `Viridis`.

- **Priority rationale:** Eliminates silent colormap corruption where `ColorScale::Custom(_)` mapped to index `0` (`Viridis`) on GPU pipelines while Vello and SVG used the custom function.
- **Independent test:** Shader LUT upload and sampling unit tests in `gpui-px` and `gpui-d3rs` (`offscreen`, `retained`, `colormap_palette_tests`, plus `wgpu` / `Metal` integration tests).
- **Acceptance criteria:**
  1. **Given** a `ColorScale::Custom(f)` passed to `MeshPlot` in 2D or 3D mode, **When** `MeshColorConfig` is constructed, **Then** `ColorScale::sample_lut_rgba_f32()` samples 256 stops into `MeshColorConfig::custom_lut` while `ColorScale::to_colormap_index()` preserves its existing integer contract (`0` for `Custom(_)`) for Python and existing unit tests.
  2. **Given** `MeshColorConfig` with `custom_lut: Some(...)`, **When** rendered by `WgpuMeshRenderer` (`MESH_WGSL`), `WgpuMesh3DRenderer` (`MESH_3D_WGSL`), `MetalMeshRenderer` (`MESH_MSL` / `MESH_3D_MSL`), or `offscreen.rs`, **Then** every backend samples and linearly interpolates the 256-entry custom LUT instead of falling back to built-in `Viridis`, and `textureSample` calls in WGSL satisfy Naga uniform control-flow rules.

### Edge cases and failure modes { #edge-cases }

- **Non-window `build()` and pre-render test helpers:** `Button::build()`, `IconButton::build_with_theme()`, `RadioGroup::build_with_theme()`, `Accordion::build_with_theme()`, `DragList::build_with_theme()`, `SplitPane::build_with_theme()`, `Resizable::build()`, `ScrollArea::build_with_theme()`, `VisuallyHidden::build()`, `Button::focus_handle_for(id, cx)`, and `interaction::store_drag_state` are called without `&mut Window` in existing unit and integration tests. Migrating `RenderOnce::render` to `window.use_keyed_state` and window-scoped helpers must keep those public signatures compiling and passing without requiring a breaking signature change.
- **Retained `gpui-fast` partial frame renders:** When GPUI splices a dirty child entity (`Entity<V>`) without re-rendering its parent (`MiniAppShell`), or when `Render::render` returns before GPUI's `Element::request_layout` runs child `RenderOnce` widgets and `AnyView`s, wrapping `Render::render` alone would sweep the wrong scope. Placing an `AccessibilityScope` `Element` around each entity's returned subtree (executing at `Element::request_layout`) and tracking per-entity generations via an internal `RefCell` scratch tracker before any `global_mut::<AccessibilityTree>()` call prevents missed sweeps, sibling deletion, and spurious global change notifications on unchanged frames.
- **NaN and invalid domain bounds in `acoustics` SVG export:** Non-finite or non-positive frequencies passed to `BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `MultiTierOverlay`, or `DirectivitySonogram` must propagate `ChartError` reliably during `to_svg()` and `to_svg_with_options()`, while `accessibility_summary()` summarizes finite values safely without panicking on empty or NaN slices.
- **Naga uniformity analysis, texel-center UVs, and shader parity on `wasm32`:** In `MESH_WGSL` and `MESH_3D_WGSL`, computing `safe_t` and sampling at `(safe_t * 255.0 + 0.5) / 256.0` before the non-finite `discard` branch prevents NaN UVs, satisfies Naga uniform control-flow checks across Metal, Vulkan, DX12, and browser WebGPU (`wasm32`), and aligns texel centers with Metal (`t * 255.0`) and `offscreen.rs`, while keeping `VIRIDIS`, `PLASMA`, and `INFERNO` inline anchor literals intact for `colormap_palette_tests.rs`.
- **Host `MetalToolchain` absence during local checks:** On macOS hosts missing Xcode's `MetalToolchain`, targets that link `gpui_apple` (`cargo test` across `[dev-dependencies]` containing `gpui-miniapp` or `gpui_macos`, `gpui-px --features gpui` via `dep:gpui-miniapp`, and `--features vello-metal` / `gpu-metal`) cannot compile `shaders.metal`. Non-Metal `--lib` `cargo check` targets (`gpui-ui-kit --lib`, `gpui-audio-kit --no-default-features --lib`, `gpui-d3rs --no-default-features --lib`, `gpui-d3rs --no-default-features --features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib`, `gpui-px --no-default-features --features gpu-3d --lib`, and `gpui-scene3d --features png,gpui-gpu --lib`) compile locally and must stay green.

## Functional requirements { #functional-requirements }

- **FR-001:** All 14 `gpui-ui-kit` widget modules (`input.rs`, `number_input.rs`, `select.rs`, `scroll_area.rs`, `button.rs`, `icon_button.rs`, `radio_group.rs`, `accordion.rs`, `drag_list.rs`, `split_pane.rs`, `resizable.rs`, `swipe_panel.rs`, `visually_hidden.rs`, `interaction.rs`) and 3 `gpui-audio-kit` interactive controls (`potentiometer.rs`, `vertical_slider.rs`, `volume_knob.rs`) `MUST` store per-instance UI state (focus handles, edit buffers, scroll anchors/handles, open states, dropdown placements, drag states, and panel sizes) in `window.use_keyed_state` or `(WindowId, ElementId)` window-scoped storage during `RenderOnce::render`, preventing cross-window collisions on identical `ElementId` values.
- **FR-002:** Public compatibility helpers (`Button::focus_handle_for`, `cleanup_input_state`, `cleanup_stale_input_states`, `clear_all_input_states`, `input_state_count`, `is_input_editing`, `cleanup_number_input_state`, `is_number_input_editing`, `store_drag_state`, `mark_drag_moved`, `drag_has_moved`, `get_drag_state`, `clear_drag_state`, and `build()` / `build_with_theme()` methods) `MUST` preserve their public signatures, while `interaction.rs` `MUST` expose `*_for_window(window_id, ...)` and `clear_window_drag_states(window_id)` helpers so window-rendered controls never collide in bare `ElementId` maps.
- **FR-003:** `gpui-scene3d/src/element.rs` `MUST` clean up per-window `UNKEYED_WINDOWS` entries when a window closes (via `cx.on_window_closed` registered once per `WindowId`), releasing retained `ElementState`, `RenderImage`, depth, and `MeshBvh` allocations without leaking closed windows.
- **FR-004:** `AccessibilityExt` and `AccessibilityScope` in `crates/gpui-ui-kit/src/accessibility.rs` `MUST` expose `begin_accessibility_frame`, `end_accessibility_frame`, `begin_entity_accessibility_frame`, `end_entity_accessibility_frame`, `register_accessible_for_entity`, and `clear_accessible_entity`, wrapping entity subtrees at the `Element::request_layout` boundary so child `RenderOnce` and `AnyView` renders execute inside their owning `EntityId` scope, removing stale nodes within that `EntityId` partition without discarding sibling `gpui-fast` retained partitions or calling `global_mut::<AccessibilityTree>()` when no node changed or went stale.
- **FR-005:** `gpui-miniapp` (`MiniAppShell` plus `observe_release` in `MiniApp::open_window` and `run_multi` where `inner_view` is typed, or `cx.on_release` on `MiniAppShell`), UI-kit entity widgets (`InputEntity`, `NumberInputEntity`, `TabsEntity`, `SwipePanelEntity`), `gpui-showcase`, `gpui-component-lab` (including `visual_capture.rs`), and `gpui-scaffolder` generated views `MUST` wire `AccessibilityScope` and entity-release cleanup hooks.
- **FR-006:** All 6 `gpui_px::acoustics` builders (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram`) `MUST` implement `to_svg(&self) -> Result<String, ChartError>`, `to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError>`, and `accessibility_summary(&self) -> ChartAccessibilitySummary` in `crates/gpui-px/src/acoustics.rs`, returning typed `ChartError` values on invalid data or dimensions and valid `AriaRole::Img` snapshots on `accessibility_summary().to_bridge_snapshot(...)`.
- **FR-007:** `ColorScale` in `crates/gpui-px/src/color_scale.rs` `MUST` provide `sample_lut_rgba_f32(&self)` returning a 256-entry RGBA float LUT (and `to_colormap_index(&self)` `MUST` preserve its existing return values), and `d3rs::mesh::gpu::MeshColorConfig` `MUST` carry `pub custom_lut: Option<Arc<MeshColorLut>>` (256-entry RGBA float array) defaulting to `None`.
- **FR-008:** `gpui-px/src/mesh_plot/mesh_plot_chart.rs` `MUST` populate and cache `MeshColorConfig::custom_lut` inside `MeshPlotState` / `VelloColorScaleKey` (zero per-frame LUT allocations on unchanged scales) for every `ColorScale` variant except `Viridis`, `Plasma`, and `Inferno` (explicitly including `ColorScale::Turbo` and `ColorScale::Custom(_)`). `gpui-d3rs/src/mesh/gpu/{shaders.rs, shaders3d.rs, shaders_metal.rs, wgpu_backend.rs, renderer3d.rs, metal_backend.rs, offscreen.rs}` `MUST` bind and linearly sample the 256-entry LUT across 2D/3D `wgpu`, `Metal` (always binding a non-null 3-slot `MTLBuffer` ring at `[[buffer(2)]]` / `[[buffer(3)]]`), and CPU offscreen backends while preserving existing inline `VIRIDIS`, `PLASMA`, and `INFERNO` paths when `custom_lut` is `None`.
- **FR-009:** All modified crates `MUST` uphold `#![forbid(unsafe_code)]` (with existing allowlist scope unchanged in `gpui-d3rs/src/mesh/gpu/metal_backend.rs`), preserve WebAssembly ([WASM](#glossary-wasm)) compatibility (`cfg(not(target_family = "wasm"))` for blocking GPU paths and uniform WGSL sampling), and stay within existing `AllocationBudget` thresholds.

## Key entities and public contracts { #entities-and-contracts }

Detailed field layouts and shader bindings appear in [data-model.md](data-model.md) and [Annex A](#annex-a-contracts).

- **Window-scoped widget state records (`gpui-ui-kit`, `gpui-audio-kit`):** Per-widget state structs (`ButtonKeyedState`, `SelectKeyedState`, `ScrollAreaKeyedState`, `DragListState`, `SplitPaneState`, `ResizableState`, `RadioGroupFocusState`, `AccordionFocusState`, `IconButtonFocusState`, `VisuallyHiddenFocusState`, `PotentiometerState`, `VerticalSliderState`, `VolumeKnobState`) stored via `window.use_keyed_state`, plus window-scoped drag APIs in `gpui_ui_kit::interaction`.
- **`UNKEYED_WINDOWS` cleanup hook (`gpui-scene3d`):** Window-close observer registered per `WindowId` in `crates/gpui-scene3d/src/element.rs` removing closed windows from `UNKEYED_WINDOWS` and exposing test inspection `unkeyed_window_count()`.
- **`AccessibilityTree`, `AccessibilityScope`, and `AccessibilityExt` (`gpui-ui-kit`):** Extended entity-scoped frame sweep (`AccessibilityScope` at `Element::request_layout`, `begin_entity_frame`, `end_entity_frame`) and `App` extension methods (`begin_accessibility_frame`, `end_accessibility_frame`, `begin_entity_accessibility_frame`, `end_entity_accessibility_frame`, `register_accessible_for_entity`, `clear_accessible_entity`).
- **Acoustics export and ARIA contracts (`gpui-px`):** `to_svg()`, `to_svg_with_options(StaticSvgOptions)`, and `accessibility_summary()` across all 6 `gpui_px::acoustics` types.
- **Custom colormap LUT pipeline (`gpui-px`, `gpui-d3rs`):** `ColorScale::sample_lut_rgba_f32()`, `MeshColorConfig::custom_lut`, 256x1 `Rgba8Unorm` 1D LUT texture/sampler in `wgpu` (`MESH_WGSL`, `MESH_3D_WGSL`), 256-entry `float4` buffer in `Metal` (`MESH_MSL`, `MESH_3D_MSL`), and LUT interpolation in `offscreen.rs`.

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading:** `gpui-ui-kit`, `gpui-audio-kit`, `gpui-px`, `gpui-miniapp`, `gpui-showcase`, `gpui-component-lab`, `gpui-scaffolder`, and `gpui-scene3d` retain `#![forbid(unsafe_code)]`, while `gpui-d3rs` retains `#![deny(unsafe_code)]` with `unsafe` isolated to `metal_backend.rs` and `metal_draw.rs` per `scripts/qa_unsafe_policy.py` (`CONST-05`). All widget state, `AccessibilityTree`, and `SceneElement` updates remain UI-thread affine.
- **Allocation and frame budget:** Steady-state `AccessibilityTree` and `MeshColorConfig` checks must avoid per-frame allocations when node metadata and custom LUT `Arc` pointers are unchanged (`BufferUploadCache` skips redundant LUT uploads, and `needs_register` skips unchanged `global_mut` writes), preserving `crates/gpui-ui-kit/tests/allocation_contracts.rs` and `crates/gpui-px/tests/mesh_plot_allocation_contracts.rs` (`CONST-11`).
- **Platform and WASM matrix:** All 5 target crates remain WASM-reachable (`CONST-08`) with zero `std::time::Instant` or `pollster` calls in WASM-compiled code paths. 1D `texture_1d<f32>` LUT bindings in `MESH_WGSL` and `MESH_3D_WGSL` use `Rgba8Unorm` with uniform sampling before `discard` so WebGPU (`wasm32`), Metal, Vulkan, and DX12 compile identically.
- **Python / IR parity disposition:** Existing `python-surface.toml` entries (`gpui_px::ColorScale::{map,to_fn,to_colormap_index,custom}`) keep their existing signatures and behavior. New Rust helper methods (`sample_lut_rgba_f32`, `acoustics` SVG/accessibility methods, `*_for_window`) are additive and do not break Track 3 (`specs/013-*`) manifest reconciliation.

## Success criteria { #success-criteria }

- **SC-001:** Zero `ElementId`-keyed `thread_local!` widget-state maps remain in `RenderOnce::render` paths across the 14 `gpui-ui-kit` modules and 2 `gpui-audio-kit` modules (plus `volume_knob.rs`), and `UNKEYED_WINDOWS` in `gpui-scene3d/src/element.rs` removes entries on window close.
- **SC-002:** `AccessibilityTree` frame and entity sweep hooks are wired in `gpui-ui-kit`, `gpui-miniapp`, `gpui-showcase`, `gpui-component-lab`, and `gpui-scaffolder` without regressing `gpui-fast` retained view caching.
- **SC-003:** All 6 `gpui_px::acoustics` builders pass `to_svg()`, `to_svg_with_options()`, error-validation, and `accessibility_summary()` unit tests.
- **SC-004:** `ColorScale::Custom(_)` renders the custom ramp across `MESH_WGSL`, `MESH_3D_WGSL`, `MESH_MSL`, `MESH_3D_MSL`, and `offscreen.rs` without breaking `colormap_palette_tests.rs` or `to_colormap_index()` tests.
- **SC-005:** All non-Metal `--lib` checks (`gpui-ui-kit --lib`, `gpui-audio-kit --no-default-features --lib`, `gpui-d3rs --no-default-features --lib`, `gpui-d3rs --no-default-features --features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib`, `gpui-px --no-default-features --features gpu-3d --lib`, and `gpui-scene3d --features png,gpui-gpu --lib`), `python3 scripts/qa_unsafe_policy.py`, `python3 scripts/qa_wasm_clock.py`, and `audit_doc.py` pass locally with exit code `0`, while `gpui-px --features gpui` (`acoustics.rs`, `mesh_plot_chart.rs`), `vello-metal` / `gpu-metal`, and `cargo test` targets pass on hosts with `MetalToolchain` installed (or Linux/Windows runners).

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- Workspace Rust edition `2024` and Minimum Supported Rust Version ([MSRV](#glossary-msrv)) `1.100` remain pinned in root `Cargo.toml` and `rust-toolchain.toml`.
- On macOS hosts lacking `MetalToolchain`, `cargo test` targets that activate `[dev-dependencies]` containing `gpui-miniapp`, `gpui_macos`, or `gpui_apple` (plus `gpui-px --features gpui`, which enables `dep:gpui-miniapp`, and `vello-metal` / `gpu-metal`) cannot compile `shaders.metal` locally and require verification on a host or Continuous Integration ([CI](#glossary-ci)) runner with `MetalToolchain` installed.

### Known gaps and audit backlog { #known-gaps }

- **GAP-001 (`Tracked in Track 2`):** Native screen-reader platform QA (`PlatformQaPending` in `accessibility_readiness_report()`) and GPUI native AccessKit forwarding for `AriaState::{Disabled, Hidden, Modal}` remain external dependencies on upstream `gpui` setters and platform runners.
- **GAP-002 (`Tracked in Track 2`):** Adding `acoustics::*` story IDs to `PUBLIC_CHART_STORY_IDS` and visual regression baselines in `gpui-component-lab` remains part of `005` `GAP-004` visual coverage follow-up rather than Track 2 headless SVG/ARIA export.

---

## Annex A: Normative API and contract catalog { #annex-a-contracts }

| Symbol or artifact | Crate / path | Feature gate | Stability / lane | Contract summary |
| :--- | :--- | :--- | :--- | :--- |
| `window.use_keyed_state` widget states (`Input`, `NumberInput`, `Select`, `ScrollArea`, `Button`, `IconButton`, `RadioGroup`, `Accordion`, `DragList`, `SplitPane`, `Resizable`, `SwipePanel`, `VisuallyHidden`) | `crates/gpui-ui-kit/src/` | `default` | `beta` / `source-beta` | Window- and view-scoped retained state inside `RenderOnce::render`; preserves non-window `build*` and `focus_handle_for` signatures. |
| `store_drag_state_for_window`, `mark_drag_moved_for_window`, `drag_has_moved_for_window`, `get_drag_state_for_window`, `clear_drag_state_for_window`, `clear_window_drag_states` | `crates/gpui-ui-kit/src/interaction.rs` | `default` | `beta` / `source-beta` | `(WindowId, ElementId)` partitioned drag state with explicit per-window teardown alongside backward-compatible unwindowed helpers. |
| `Potentiometer`, `VerticalSlider`, `VolumeKnob` keyed state | `crates/gpui-audio-kit/src/audio/` | `default` | `beta` / `source-beta` | Migrates focus handles, track bounds, and drag state into `window.use_keyed_state` per window. |
| `UNKEYED_WINDOWS` close cleanup | `crates/gpui-scene3d/src/element.rs` | `gpui` | `beta` / `source-beta` | Installs `cx.on_window_closed` per `WindowId` to drop `UnkeyedWindowState` when its window closes. |
| `AccessibilityExt` lifecycle methods & `AccessibilityTree::{begin_entity_frame, end_entity_frame}` | `crates/gpui-ui-kit/src/accessibility.rs` | `default` | `beta` / `source-beta` | Frame and per-entity sweep hooks preserving unaffected `gpui-fast` retained partitions and steady-state zero-`global_mut` invariants. |
| `BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram` (`to_svg`, `to_svg_with_options`, `accessibility_summary`) | `crates/gpui-px/src/acoustics.rs` | `gpui` (`accessibility_summary` / `to_svg`) | `beta` / `source-beta` | Deterministic SVG export with `ChartError` validation and `AriaRole::Img` `ChartAccessibilitySummary` emission. |
| `ColorScale::sample_lut_rgba_f32` & `MeshColorConfig::custom_lut` | `crates/gpui-px/src/color_scale.rs`, `crates/gpui-d3rs/src/mesh/gpu/` | `gpu-2d` / `gpu-3d` / `gpu-metal` | `beta` / `source-beta` | 256-entry RGBA float LUT sampling across WGSL (`texture_1d`), MSL (`float4` buffer), and CPU offscreen rasterization. |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Non-Metal `--lib` compile checks (local) | `cargo check -p gpui-ui-kit --lib && cargo check -p gpui-audio-kit --no-default-features --lib && cargo check -p gpui-d3rs --no-default-features --features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib && cargo check -p gpui-px --no-default-features --features gpu-3d --lib && cargo check -p gpui-scene3d --features png,gpui-gpu --lib` | Exit code 0 with zero warnings |
| Full crate test suites (`MetalToolchain` host / CI) | `cargo test -p gpui-ui-kit --lib --tests && cargo test -p gpui-audio-kit --lib --tests && RUST_TEST_THREADS=1 cargo test -p gpui-d3rs && cargo test -p gpui-px -- --test-threads=1 && cargo test -p gpui-scene3d --features "png gpui-gpu"` | Exit code 0 across all unit, integration, allocation, and shader tests |
| Unsafe boundary and WASM hygiene | `python3 scripts/qa_unsafe_policy.py && python3 scripts/qa_wasm_clock.py` | Exit code 0; zero policy or clock violations |
| Specification writing-kit audit | `python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/012-retained-state-aria-parity/spec.md` | Exit code 0 with `0 issue(s)` |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling convention and type layout contract across compiled modules or languages. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the WAI-ARIA role, state, value, and live-region taxonomy modeled in `gpui_ui_kit::accessibility`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated build and test runners with full platform SDK toolchains. | [Standing assumptions](#assumptions) |
| <a id="glossary-cpu"></a>**CPU** | Central Processing Unit, used here for the software offscreen mesh rasterizer fallback. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and pinned in `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-gpu"></a>**GPU** | Graphics Processing Unit, executing `wgpu` and Metal shader pipelines. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA colormap array sampled by mesh fragment shaders and offscreen rasterizers. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-msl"></a>**MSL** | Metal Shading Language, used by `gpui-d3rs` native macOS Metal mesh pipelines (`MESH_MSL` and `MESH_3D_MSL`). | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`), pinned in workspace `Cargo.toml` and `rust-toolchain.toml`. | [Standing assumptions](#assumptions) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders via `to_svg()` and `to_svg_with_options()`. | [Scenario 3: Deterministic `to_svg()` and `accessibility_summary()` on `gpui-px::acoustics`](#scenario-3) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting browser execution over WebGPU without native clocks or blocking polls. | [Functional requirements](#functional-requirements) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used by portable `wgpu` mesh shaders (`MESH_WGSL` and `MESH_3D_WGSL`). | [Scope and architectural role](#scope-and-role) |
