# Phase 0 research: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `012-retained-state-aria-parity`
* **Specification:** `specs/012-retained-state-aria-parity/spec.md`

## Inventory of `thread_local!` caches (`CONST-02`) { #thread-local-inventory }

Scanning `crates/gpui-ui-kit/src/`, `crates/gpui-audio-kit/src/`, and `crates/gpui-scene3d/src/` identified two distinct categories of `thread_local!` statics. Pure value-agnostic geometry/text/raster scratch caches (`markdown/{parser,table,mermaid,code_block}.rs`, `qr/paint.rs`, `workflow/canvas/draw.rs`, `thinking_orb/element.rs`, `command_palette.rs` filter index cache, `meter.rs` label/scene caches, `spectrum.rs`, `spectrum_element.rs`, `potentiometer/{knob_arc_element,tick_element}.rs`, `vertical_slider/calculate.rs`, `volume_knob/volume_knob_fill_element.rs`, and `scene3d/retained.rs` test counter) are keyed by value parameters rather than `ElementId` and remain pure render caches.

The remaining 17 widget-state and window-state files key `thread_local!` maps by bare `ElementId` (or retain `WindowId` indefinitely):

| Crate / module | Current `thread_local!` static(s) | Existing window-free API / tests | Migration strategy |
| :--- | :--- | :--- | :--- |
| `gpui-ui-kit/src/input.rs` + `input/{cleanup,misc}.rs` | `FOCUS_HANDLES`, `EDIT_STATES`, `TEXT_ORIGINS`, `FOCUS_SUBS`, `INPUT_ENTITIES` | `cleanup_input_state`, `cleanup_stale_input_states`, `clear_all_input_states`, `input_state_count`, `is_input_editing` | Move per-instance state into `window.use_keyed_state((id, "input-state"), ...)` holding `InputEntity`; back `is_input_editing()` via a lightweight window-scoped `WeakEntity` set cleaned on release and window close. |
| `gpui-ui-kit/src/number_input.rs` + `number_input/misc.rs` | `NUMBER_INPUT_FOCUS_HANDLES`, `NUMBER_INPUT_EDIT_STATES`, `NUMBER_INPUT_FOCUS_SUBS`, `NUMBER_INPUT_TEXT_ORIGINS`, `NUMBER_INPUT_ENTITIES` | `cleanup_number_input_state`, `is_number_input_editing` | Move per-instance state into `window.use_keyed_state((id, "number-input-state"), ...)` holding `NumberInputEntity`; keep `is_number_input_editing()` and `cleanup_number_input_state()` via weak window-scoped tracker. |
| `gpui-ui-kit/src/select.rs` | `SELECT_FOCUS_HANDLES`, `SELECT_FOCUS_SUBS`, `SELECT_SCROLL_HANDLES`, `SELECT_OPEN_STATES`, `SELECT_PLACEMENTS` | `dropdown_placement()` pure math only | Replace all 5 maps with `window.use_keyed_state((id, "select-state"), ...)` storing `SelectKeyedState`. |
| `gpui-ui-kit/src/scroll_area.rs` | `SCROLL_AREA_STATES` | `build_with_theme(&Theme)` passes `None` state | Use `window.use_keyed_state((id, "scroll-area"), ...)` inside `RenderOnce::render`; keep `build_with_theme` stateless. |
| `gpui-ui-kit/src/button.rs` + `button/misc.rs` + `button_set.rs` | `BUTTON_FOCUS_HANDLES`, `BUTTON_SCROLL_ANCHORS` | `Button::focus_handle_for(id, cx)`, `Button::build()`, `Button::build_with_theme_and_design()` | Use `window.use_keyed_state((id, "button-state"), ...)` in `Button::render` and `ButtonSet::render`; support `focus_handle_for` via bounded pre-reg table consumed into keyed state, and key scroll anchors by `(WindowId, ElementId)` cleaned on window close. |
| `gpui-ui-kit/src/icon_button.rs` | `ICON_BUTTON_FOCUS_HANDLES` | `build_with_theme` / `build_with_theme_and_design` (stateless) | Replace with `window.use_keyed_state((id, "icon-button-focus"), ...)`. |
| `gpui-ui-kit/src/radio_group.rs` | `RADIO_GROUP_FOCUS_HANDLES` | `build_with_theme` / `build_with_theme_and_design` (optional `focus_handle`) | Replace with `window.use_keyed_state((id, "radio-group-focus"), ...)` in `RenderOnce::render`. |
| `gpui-ui-kit/src/accordion.rs` | `ACCORDION_FOCUS_HANDLES` | `build_with_theme` (empty `header_focus` when unrendered) | Replace with `window.use_keyed_state((id, "accordion-focus"), ...)` holding per-header focus map in `RenderOnce::render`. |
| `gpui-ui-kit/src/drag_list.rs` | `DRAG_LIST_DRAG_STATE` | `build_with_theme` unit test | Pass `Entity<DragListState>` from `window.use_keyed_state` in `RenderOnce::render`; `build_with_theme` uses ephemeral local `Rc<Cell<_>>`. |
| `gpui-ui-kit/src/split_pane.rs` | `SPLIT_PANE_DRAG_STATES` | `build_with_theme` / `build_with_theme_and_design` | Pass `Entity<SplitPaneDragStateCell>` from `window.use_keyed_state` in `RenderOnce::render`; direct `build_with_theme` uses ephemeral local `Rc<RefCell<_>>`. |
| `gpui-ui-kit/src/resizable.rs` | `RESIZABLE_DRAG_STATES`, `RESIZABLE_SIZES` | `build()` / `build_with_theme_and_design()` + GPUI drag tests | Pass `Entity<ResizableKeyedState>` from `window.use_keyed_state` in `RenderOnce::render`; direct `build()` uses ephemeral local `Rc<RefCell<_>>`, and update internal GPUI tests to assert multi-window isolation. |
| `gpui-ui-kit/src/swipe_panel.rs` | `SWIPE_PANEL_ENTITIES` | None (`RenderOnce::render` only) | Replace with `window.use_keyed_state((id, "swipe-panel"), ...)`. |
| `gpui-ui-kit/src/visually_hidden.rs` | `VISUALLY_HIDDEN_FOCUS_HANDLES` | `build()` (`focus_handle = None`) | Replace with `window.use_keyed_state((id, "visually-hidden-focus"), ...)` when `self.focusable` is true. |
| `gpui-ui-kit/src/interaction.rs` | `DRAG_STATES`, `DRAG_MOVED_STATES` | `tests/components/interaction_test.rs` (`store_drag_state` without `WindowId`) | Keep legacy unwindowed signatures mapped to `WindowId = None` (`Option<WindowId>`), add `*_for_window(window_id, ...)` + `clear_window_drag_states(window_id)` + `on_window_closed` cleanup, and migrate `Slider` to keyed state. |
| `gpui-audio-kit/src/audio/potentiometer.rs` | `POTENTIOMETER_FOCUS_HANDLES` (+ `interaction` drag keys) | None (`RenderOnce::render` only) | Replace with `window.use_keyed_state((id, "potentiometer-state"), ...)` holding `FocusHandle` and drag state. |
| `gpui-audio-kit/src/audio/vertical_slider.rs` | `VERTICAL_SLIDER_FOCUS_HANDLES`, `VERTICAL_SLIDER_TRACK_BOUNDS` (+ `interaction` drag keys) | None (`RenderOnce::render` only) | Replace with `window.use_keyed_state((id, "vertical-slider-state"), ...)` holding `FocusHandle`, `track_bounds`, and drag state. |
| `gpui-audio-kit/src/audio/volume_knob.rs` | Uses `interaction::store_drag_state` with bare `ElementId` | None (`RenderOnce::render` only) | Store drag state in `window.use_keyed_state((id, "volume-knob-state"), ...)` or pass `window_id` to `*_for_window`. |
| `gpui-scene3d/src/element.rs` | `UNKEYED_WINDOWS` (`WindowId -> UnkeyedWindowState`) | `unkeyed_slots_retain_and_evict_previous_frames_without_leaking` | Register `cx.on_window_closed` once per `WindowId` when creating an `UnkeyedWindowState` entry to remove closed windows and drop retained `ElementState`s. |

## `AccessibilityTree` lifecycle and `gpui-fast` retention findings { #aria-lifecycle-findings }

Inspection of `gpui/crates/gpui/src/fast/splice.rs` and `crates/gpui-ui-kit/src/accessibility.rs` confirmed that under `gpui-fast` retained rendering:

- When a dirty child entity (`Entity<V>`) re-renders, its parent view (`MiniAppShell`) does not re-render (`splice_paint` copies parent draw stretches).
- Conversely, when a parent view re-renders, unchanged `.cached()` child entities are not re-invoked.
- Calling `AccessibilityTree::begin_frame()` / `end_frame()` globally from `MiniAppShell::render` alone would miss child-only updates and would drop `.cached()` child nodes on full parent redraws.

**Decision:** Keep `begin_frame()` / `end_frame()` on `AccessibilityExt` for full-frame capture contexts (`visual_capture.rs` in `gpui-showcase` and `gpui-component-lab`), and introduce an `AccessibilityScope` element wrapper executing at `Element::request_layout` (where child `RenderOnce` widgets and `AnyView`s actually call `render()`). Track per-entity active scopes and `last_seen_generation` inside an internal `RefCell` scratch tracker on `AccessibilityTree` so `begin_entity_accessibility_frame` / `end_entity_accessibility_frame` and `needs_register` never trigger `global_mut::<AccessibilityTree>()` on unchanged frames, pruning `entity_partitions[entity_id]` only when stale nodes exist. Wire `observe_release` in `MiniApp::open_window` and `run_multi` (where `inner_view: Entity<V>` is typed, or `cx.on_release` on `MiniAppShell`) alongside `InputEntity`, `NumberInputEntity`, `TabsEntity`, `SwipePanelEntity`, `gpui-showcase`, `gpui-component-lab`, and `gpui-scaffolder`.

## `gpui-px::acoustics` export and accessibility findings { #acoustics-findings }

All 6 builders in `crates/gpui-px/src/acoustics.rs` (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram`) are gated behind `#[cfg(feature = "gpui")]` for rendering (`build()` or `render()`), while their structs and math helpers compile unconditionally. Unlike core `gpui-px` charts, `BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, and `MultiTierOverlay` accept `(width, height)` as arguments to `build()` rather than storing them as struct fields, whereas `DirectivitySonogram` stores `width` and `height`.

**Decision:** Implement `to_svg(&self) -> Result<String, ChartError>` (using `StaticSvgOptions::default()` on the 5 unsized structs and `StaticSvgOptions::new(self.width, self.height)` on `DirectivitySonogram`), `to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError>`, and `accessibility_summary(&self) -> ChartAccessibilitySummary` on all 6 structs. Compose `BodePlot` (3 stacked rows) and `MultiTierOverlay` (2 stacked rows) by transforming inner `<svg>` sub-chart outputs generated via `line(...).to_svg_with_options(...)` into stacked `<g transform="translate(0, y)">` layers under one root `<svg>`, guaranteeing identical `ChartError` validation and deterministic output.

## `ColorScale::Custom(_)` GPU shader findings { #colorscale-gpu-findings }

Cross-crate grep across `gpui-px`, `gpui-d3rs`, and `gpui-scene3d` established that:

- `gpui-d3rs::gpu2d` and `vello2d` evaluate `color_scale: Arc<dyn Fn(f64) -> D3Color>` on CPU per vertex/band and already support `ColorScale::Custom(_)`.
- `gpui-scene3d` uses `TransferFunction` with a 1,024-texel `Rgba16Float` `texture_1d<f32>` LUT (`gpu_render.rs`), which already supports custom stops.
- `gpui-d3rs::gpu3d` uses the 8-variant `Colormap` enum rather than `ColorScale`.
- `gpui-px::mesh_plot` (`mesh_plot_chart.rs` lines 3773, 3857, 4011, 4049) converts `ColorScale` via `to_colormap_index() -> u32`, which returns `0` (`Viridis`) for `ColorScale::Custom(_)`, maps `ColorScale::Turbo` (D3 `SequentialScheme::turbo()`) to `8` (falling into `coolwarm` in shaders instead of the shader's 5th-order polynomial `turbo`), and mis-maps `Magma` (`3` -> `turbo`) and `4..=15` (`coolwarm`) on `gpui-d3rs/src/mesh/gpu/`.
- `crates/gpui-python-runtime/python/tests/test_native.py` asserts `ColorScale.VIRIDIS.to_colormap_index() == 0`, `GREYS.to_colormap_index() == 6`, and `custom.to_colormap_index() == 0`.
- `crates/gpui-d3rs/bin/showcase/showcase_modules/meshes.rs:173` constructs `MeshColorConfig` without `..MeshColorConfig::default()` and must be updated alongside `MeshColorConfig`.

**Decision:** Keep `ColorScale::to_colormap_index()` unchanged. Add `ColorScale::sample_lut_rgba_f32(&self)` returning a 256-entry RGBA float array (`[[f32, 4], 256]` alias `MeshColorLut`) and `MeshColorConfig::custom_lut: Option<Arc<MeshColorLut>>` (default `None`). Populate and cache `custom_lut` inside `MeshPlotState` / `VelloColorScaleKey` in `mesh_plot_chart.rs` (zero per-frame allocations on unchanged scales) for ALL `ColorScale` variants except `Viridis` (`0`), `Plasma` (`1`), and `Inferno` (`2`), explicitly including `ColorScale::Turbo` and `ColorScale::Custom(_)`. Bind a 256x1 `Rgba8Unorm` 1D `texture_1d<f32>` + linear `sampler` in `wgpu_backend.rs` (`MESH_WGSL`) and `renderer3d.rs` (`MESH_3D_WGSL`) using `safe_t` and texel-center `(safe_t * 255.0 + 0.5) / 256.0` before `discard`. In `metal_backend.rs`, always bind a non-null 3-slot `MTLBuffer` ring (`FIELD_RING_SLOTS = 3`) at `[[buffer(2)]]` (`MESH_MSL`) / `[[buffer(3)]]` (`MESH_3D_MSL`), updating only on LUT change, and linearly interpolate `custom_lut` in `offscreen.rs`.

## Local buildability probes { #buildability-probes }

Executed non-destructive `cargo check` and `cargo test --no-run` probes across all 5 affected crates on the macOS host:

- **Passing non-Metal `--lib` targets:**
  - `cargo check -p gpui-ui-kit --lib` (default `vello` + `gpui`)
  - `cargo check -p gpui-audio-kit --no-default-features --lib` (includes `gpui` + `gpui-ui-kit`, excludes `vello-metal`)
  - `cargo check -p gpui-d3rs --no-default-features --lib` and `--features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib`
  - `cargo check -p gpui-px --no-default-features --lib` and `--features gpu-3d --lib` (`color_scale.rs`, `error.rs`, `chart_capabilities.rs`)
  - `cargo check -p gpui-scene3d --no-default-features --features png,gpu --lib` and `--features png,gpui-gpu --lib`
- **Host `MetalToolchain` blocker:** `gpui-px --no-default-features --features gpui,gpu-3d --lib` (needed by `#[cfg(feature = "gpui")]` `acoustics.rs` and `mesh_plot_chart.rs` because `gpui-px/gpui` enables `dep:gpui-miniapp` which pulls `gpui_macos`), `vello-metal` / `gpu-metal`, and `cargo test --no-run` across all 5 crates activate `sotf-gpui-toolkit-gpui-apple`, failing with `cannot execute tool 'metal' due to missing Metal Toolchain` (`xcodebuild -downloadComponent MetalToolchain`). Full verification of `gpui-px --features gpui`, `metal_backend.rs`, `shaders_metal.rs`, and `cargo test` requires a `MetalToolchain`-equipped macOS or CI host (or Linux/Windows runner for portable `wgpu` paths).

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the accessibility tree and snapshot taxonomy modeled in `gpui-ui-kit`. | [`AccessibilityTree` lifecycle and `gpui-fast` retention findings](#aria-lifecycle-findings) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated build and test runners with full platform SDK toolchains. | [Local buildability probes](#buildability-probes) |
| <a id="glossary-cpu"></a>**CPU** | Central Processing Unit, executing the software offscreen mesh rasterizer fallback. | [`ColorScale::Custom(_)` GPU shader findings](#colorscale-gpu-findings) |
| <a id="glossary-gpu"></a>**GPU** | Graphics Processing Unit, executing `wgpu` and Metal shader pipelines. | [`ColorScale::Custom(_)` GPU shader findings](#colorscale-gpu-findings) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA colormap array sampled by mesh shaders and offscreen rasterizers. | [`ColorScale::Custom(_)` GPU shader findings](#colorscale-gpu-findings) |
| <a id="glossary-msl"></a>**MSL** | Metal Shading Language, used by `gpui-d3rs` native macOS Metal mesh pipelines. | [`ColorScale::Custom(_)` GPU shader findings](#colorscale-gpu-findings) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders. | [`gpui-px::acoustics` export and accessibility findings](#acoustics-findings) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used by portable `wgpu` mesh shaders. | [`ColorScale::Custom(_)` GPU shader findings](#colorscale-gpu-findings) |
