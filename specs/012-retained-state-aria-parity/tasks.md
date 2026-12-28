---
description: "Task breakdown for specs/012-retained-state-aria-parity (Track 2)"
---

# Tasks: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Input:** Design documents from `/specs/012-retained-state-aria-parity/`
* **Prerequisites:** `plan.md`, `spec.md`, `research.md`, `data-model.md`, `quickstart.md`

## Format: `[ID] [P?] [Story] Description`

- **[P]:** Safe to execute in parallel across disjoint files and crates
- **[Story]:** Scenario label from `spec.md` (`US1`..`US4`)

## Phase 1: Foundational contracts (`US1`, `US2`, `US4`)

- [X] T001 [P] [US1] Add `(Option<WindowId>, ElementId)` partitioning, `*_for_window`, and `clear_window_drag_states` while preserving existing public helper signatures in `crates/gpui-ui-kit/src/interaction.rs`
- [X] T002 [P] [US2] Add `AccessibilityScope` (`Element::request_layout` boundary), `begin_entity_frame`, `end_entity_frame`, `RefCell` generation tracking avoiding spurious `global_mut::<AccessibilityTree>()` on unchanged frames, and `AccessibilityExt` lifecycle methods (`begin_accessibility_frame`, `end_accessibility_frame`, `begin_entity_accessibility_frame`, `end_entity_accessibility_frame`, `register_accessible_for_entity`, `clear_accessible_entity`) in `crates/gpui-ui-kit/src/accessibility.rs`
- [X] T003 [P] [US4] Add `ColorScale::sample_lut_rgba_f32(&self)` returning a 256-entry RGBA float LUT (preserving `to_colormap_index()`) in `crates/gpui-px/src/color_scale.rs`, add `pub custom_lut: Option<Arc<MeshColorLut>>` (256-entry RGBA float array, default `None`) to `MeshColorConfig` in `crates/gpui-d3rs/src/mesh/gpu/retained.rs`, and update the `MeshColorConfig` literal in `crates/gpui-d3rs/bin/showcase/showcase_modules/meshes.rs:173`

## Phase 2: Window-scoped keyed state migration (`US1`)

- [X] T004 [P] [US1] Migrate `Input` (`crates/gpui-ui-kit/src/input.rs`, `crates/gpui-ui-kit/src/input/cleanup.rs`, `crates/gpui-ui-kit/src/input/misc.rs`) and `NumberInput` (`crates/gpui-ui-kit/src/number_input.rs`, `crates/gpui-ui-kit/src/number_input/misc.rs`) to `window.use_keyed_state` while keeping `is_*_editing` and `cleanup_*` APIs accurate, and update inline `#[cfg(test)]` tests in `crates/gpui-ui-kit/src/input/misc.rs:190-318` and `crates/gpui-ui-kit/src/number_input/misc.rs:155-267`
- [X] T005 [P] [US1] Migrate `Select` (`crates/gpui-ui-kit/src/select.rs`) and `ScrollArea` (`crates/gpui-ui-kit/src/scroll_area.rs`) to `window.use_keyed_state`
- [X] T006 [P] [US1] Migrate `Button` (`crates/gpui-ui-kit/src/button.rs`, `crates/gpui-ui-kit/src/button/misc.rs`, `crates/gpui-ui-kit/src/button_set.rs`), `IconButton` (`crates/gpui-ui-kit/src/icon_button.rs`), `RadioGroup` (`crates/gpui-ui-kit/src/radio_group.rs`), `Accordion` (`crates/gpui-ui-kit/src/accordion.rs`), `SwipePanel` (`crates/gpui-ui-kit/src/swipe_panel.rs`), and `VisuallyHidden` (`crates/gpui-ui-kit/src/visually_hidden.rs`) `RenderOnce::render` state to `window.use_keyed_state` while preserving `Button::focus_handle_for` and non-window `build*` signatures, and update the inline `#[cfg(test)]` test in `crates/gpui-ui-kit/src/button.rs:602-610`
- [X] T007 [P] [US1] Migrate `DragList` (`crates/gpui-ui-kit/src/drag_list.rs`), `SplitPane` (`crates/gpui-ui-kit/src/split_pane.rs`), `Resizable` (`crates/gpui-ui-kit/src/resizable.rs`), and `Slider` (`crates/gpui-ui-kit/src/slider.rs`) drag/size state inside `RenderOnce::render` to `window.use_keyed_state` (preserving `build*` signatures), and update inline `#[cfg(test)]` tests in `crates/gpui-ui-kit/src/resizable.rs:604-778`
- [X] T008 [P] [US1] Migrate `Potentiometer` (`crates/gpui-audio-kit/src/audio/potentiometer.rs`), `VerticalSlider` (`crates/gpui-audio-kit/src/audio/vertical_slider.rs`), and `VolumeKnob` (`crates/gpui-audio-kit/src/audio/volume_knob.rs`) focus, track-bounds, and drag state to `window.use_keyed_state`
- [X] T009 [P] [US1] Register `cx.on_window_closed` per `WindowId` for `UNKEYED_WINDOWS` cleanup (and expose `unkeyed_window_count` for tests) in `crates/gpui-scene3d/src/element.rs`
- [X] T010 [US1] Add multi-window state-isolation and window-close cleanup tests across `crates/gpui-ui-kit/tests/`, `crates/gpui-audio-kit/tests/`, and `crates/gpui-scene3d/src/element.rs`

## Phase 3: `AccessibilityTree` lifecycle wiring (`US2`)

- [X] T011 [P] [US2] Wrap entity subtrees with `AccessibilityScope` at `Element::request_layout` and wire `observe_release` cleanup into `InputEntity` (`crates/gpui-ui-kit/src/input.rs`), `NumberInputEntity` (`crates/gpui-ui-kit/src/number_input.rs`), `TabsEntity` (`crates/gpui-ui-kit/src/tabs.rs`), and `SwipePanelEntity` (`crates/gpui-ui-kit/src/swipe_panel.rs`)
- [X] T012 [P] [US2] Wire `AccessibilityScope` (`MiniAppShell` in `crates/gpui-miniapp/src/mini_app_shell.rs`), `observe_release` cleanup in `MiniApp::open_window` and `run_multi` (`crates/gpui-miniapp/src/mini_app.rs` where `inner_view` is typed, or `cx.on_release` on `MiniAppShell`), and `gpui-scaffolder` generated root views (`crates/gpui-scaffolder/src/lib.rs`)
- [X] T013 [P] [US2] Wire `AccessibilityScope` and frame or entity sweep hooks into `gpui-showcase` (`crates/gpui-showcase/src/showcase.rs`, `crates/gpui-showcase/src/visual_capture.rs`) and `gpui-component-lab` (`crates/gpui-component-lab/src/lab_ui/component_lab.rs`, `crates/gpui-component-lab/src/lab_ui/visual_capture.rs`)
- [X] T014 [US2] Add unit and integration tests proving unmounted nodes sweep on entity re-render and entity drop while unchanged `gpui-fast` retained partitions keep their nodes and steady-state renders skip `global_mut::<AccessibilityTree>()` in `crates/gpui-ui-kit/` and `crates/gpui-miniapp/`

## Phase 4: `gpui-px::acoustics` SVG export and ARIA summaries (`US3`)

- [X] T015 [US3] Implement `to_svg()`, `to_svg_with_options()`, and `accessibility_summary()` for `BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, and `DirectivitySonogram` in `crates/gpui-px/src/acoustics.rs`
- [X] T016 [P] [US3] Update `crates/gpui-px/src/lib/chart_capabilities.rs` evidence notes for `acoustics` SVG export and accessibility summaries if needed
- [X] T017 [US3] Add unit tests covering valid SVG export, `ChartError` validation, and `accessibility_summary().to_bridge_snapshot(...)` across all 6 acoustics builders in `crates/gpui-px/src/acoustics.rs` (or `crates/gpui-px/tests/`)

## Phase 5: `ColorScale::Custom(_)` GPU LUT shader pipeline (`US4`)

- [X] T018 [P] [US4] Add uniform NaN-safe texel-center `(safe_t * 255.0 + 0.5) / 256.0` `texture_1d<f32>` LUT binding and sampling before `discard` to `MESH_WGSL` (`crates/gpui-d3rs/src/mesh/gpu/shaders.rs`) and `MESH_3D_WGSL` (`crates/gpui-d3rs/src/mesh/gpu/shaders3d.rs`), wiring LUT upload and `BufferUploadCache` in `crates/gpui-d3rs/src/mesh/gpu/wgpu_backend.rs` and `crates/gpui-d3rs/src/mesh/gpu/renderer3d.rs`
- [X] T019 [P] [US4] Add 256-entry `float4` LUT buffer binding and linear sampling to `MESH_MSL` (`crates/gpui-d3rs/src/mesh/gpu/shaders_metal.rs`) and `MESH_3D_MSL` (`crates/gpui-d3rs/src/mesh/gpu/shaders3d.rs`), and always bind a valid non-null 3-slot `MTLBuffer` ring (`FIELD_RING_SLOTS = 3`, updating only on LUT change) at `[[buffer(2)]]` / `[[buffer(3)]]` in `crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs`
- [X] T020 [P] [US4] Add `custom_lut` linear interpolation to `crates/gpui-d3rs/src/mesh/gpu/offscreen.rs`
- [X] T021 [US4] Populate and cache `MeshColorConfig::custom_lut` inside `MeshPlotState` / `VelloColorScaleKey` (zero per-frame allocations on unchanged scales) for every `ColorScale` variant except `Viridis`, `Plasma`, and `Inferno` (explicitly including `ColorScale::Turbo` and `ColorScale::Custom(_)`) in `crates/gpui-px/src/mesh_plot/mesh_plot_chart.rs`
- [X] T022 [US4] Add unit and shader tests verifying `ColorScale::Custom(_)`, `ColorScale::Turbo`, and other LUT-backed `ColorScale` variants in `crates/gpui-d3rs/src/mesh/gpu/offscreen.rs`, `crates/gpui-d3rs/tests/colormap_palette_tests.rs`, and `crates/gpui-px/tests/mesh_plot_wgpu_product.rs`

## Phase 6: Final cross-workspace verification

- [X] T023 Run non-Metal `--lib` checks (`gpui-ui-kit --lib`, `gpui-audio-kit --no-default-features --lib`, `gpui-d3rs --no-default-features --lib`, `gpui-d3rs --no-default-features --features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib`, `gpui-px --no-default-features --features gpu-3d --lib`, and `gpui-scene3d --features png,gpui-gpu --lib`), `python3 scripts/qa_unsafe_policy.py`, `python3 scripts/qa_wasm_clock.py`, and `audit_doc.py` on all `specs/012-*` documents, explicitly reporting `MetalToolchain`-blocked targets (`gpui-px --features gpui` / `acoustics.rs` / `mesh_plot_chart.rs`, `vello-metal` / `gpu-metal`, `shaders_metal.rs` / `metal_backend.rs`, and `cargo test` suites) for a `MetalToolchain`-equipped runner

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the accessibility tree and snapshot model in `gpui-ui-kit`. | [Phase 3: `AccessibilityTree` lifecycle wiring](#phase-3-accessibilitytree-lifecycle-wiring-us2) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA colormap array sampled by mesh shaders and offscreen rasterizers. | [Phase 1: Foundational contracts](#phase-1-foundational-contracts-us1-us2-us4) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders. | [Phase 4: `gpui-px::acoustics` SVG export and ARIA summaries](#phase-4-gpui-pxacoustics-svg-export-and-aria-summaries-us3) |
