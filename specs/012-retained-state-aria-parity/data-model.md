# Phase 1 data model: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `012-retained-state-aria-parity`
* **Specification:** `specs/012-retained-state-aria-parity/spec.md`

## Window-scoped widget state records { #widget-state-model }

Widgets rendered via `RenderOnce::render(self, window: &mut Window, cx: &mut App)` persist transient state through `window.use_keyed_state(key, cx, init)`. GPUI stores keyed entities inside `Window` partitioned by `(current_view, ElementId)` and releases them automatically when the element unmounts or the window closes.

| Widget or module | Key suffix | Stored state fields | Compatibility bridge |
| :--- | :--- | :--- | :--- |
| `Input` | `(id, "input-state")` | `Entity<InputEntity>` (`focus_handle`, `edit_state`, `last_text_origin_x`, `focus_sub: Option<(WindowId, Subscription)>`) | Weak active-editor registry `(WindowId, ElementId) -> WeakEntity<InputEntity>` for `is_input_editing()`, `input_state_count()`, `cleanup_*`, `clear_all_input_states()` |
| `NumberInput` | `(id, "number-input-state")` | `Entity<NumberInputEntity>` (`focus_handle`, `edit_state`, `text_origin_x`, `focus_sub: Option<(WindowId, Subscription)>`) | Weak active-editor registry `(WindowId, ElementId) -> WeakEntity<NumberInputEntity>` for `is_number_input_editing()`, `cleanup_number_input_state()` |
| `Select` | `(id, "select-state")` | `focus_handle`, `focus_sub`, `scroll_handle`, `was_open: bool`, `placement: (bool, f32)` | `dropdown_placement()` remains pure |
| `ScrollArea` | `(id, "scroll-area")` | `ScrollAreaState` (`handle`, `focus`, `drag`, `last_scroll_activity`) | `build_with_theme(&Theme)` passes `None` state |
| `Button` / `ButtonSet` | `(id, "button-state")` | `focus_handle`, `scroll_anchor: Option<ScrollAnchor>` | Bounded pre-registration map for `Button::focus_handle_for(id, cx)` and `(WindowId, ElementId)` scroll-anchor lookup cleaned on window close |
| `IconButton` | `(id, "icon-button-focus")` | `FocusHandle` | `build_with_theme*` stays stateless |
| `RadioGroup` | `(id, "radio-group-focus")` | `FocusHandle` | `build_with_theme*` accepts optional `focus_handle` |
| `Accordion` | `(id, "accordion-focus")` | `FxHashMap<String, FocusHandle>` per header id | `build_with_theme` keeps empty `header_focus` |
| `DragList` | `(id, "drag-list")` | `Option<(usize, Option<usize>)>` | `build_with_theme` uses ephemeral local `Rc<Cell<_>>` |
| `SplitPane` | `(id, "split-pane")` | `Option<SplitPaneDragState>` | `build_with_theme*` uses ephemeral local `Rc<RefCell<_>>` |
| `Resizable` | `(id, "resizable")` | `drag: Option<ResizableDragState>`, `size: (Option<f32>, Option<f32>)` | `build()` / `build_with_theme*` uses ephemeral local `Rc<RefCell<_>>` |
| `SwipePanel` | `(id, "swipe-panel")` | `Entity<SwipePanelEntity>` | `RenderOnce::render` only |
| `VisuallyHidden` | `(id, "visually-hidden-focus")` | `FocusHandle` (when `focusable == true`) | `build()` keeps `focus_handle = None` |
| `interaction` (`Slider`, `Potentiometer`, `VerticalSlider`, `VolumeKnob`) | `(id, "*-state")` | Widget `FocusHandle`, `track_bounds: Option<(f32, f32)>`, `drag: Option<(DragState, bool)>` | `interaction.rs` partitions shared drag maps by `(Option<WindowId>, ElementId)` with `*_for_window` and `clear_window_drag_states` |
| `SceneElement` (`UNKEYED_WINDOWS`) | `WindowId` in `UNKEYED_WINDOWS` | `UnkeyedWindowState` (`epoch`, `used_in_epoch`, `slots: Vec<ElementState>`, `close_hook_installed: bool`) | One `cx.on_window_closed` observer per `WindowId` removes closed windows from `UNKEYED_WINDOWS` |

## `AccessibilityTree` entity and frame state machine { #aria-state-model }

`AccessibilityTree` supports two complementary sweep scopes without breaking `gpui-fast` retained rendering:

```text
Unchanged frame:
  AccessibilityScope::request_layout -> begin_entity_accessibility_frame(entity_id) via &RefCell
  register_accessible / register_accessible_for_entity
    -> needs_register == false -> stamps entity generation in RefCell, skips global_mut::<AccessibilityTree>()
  end_entity_accessibility_frame(entity_id)
    -> checks RefCell tracker -> no stale nodes -> skips global_mut::<AccessibilityTree>() (0 dirty notifications)

Entity-scoped render (InputEntity, TabsEntity, MiniAppShell, Showcase, ComponentLab):
  AccessibilityScope::request_layout wraps child Element::request_layout
    -> begin_entity_accessibility_frame(entity_id) pushes entity_id on entity_stack, increments entity generation
  child RenderOnce widgets / AnyViews execute render() during request_layout
    -> register_accessible(node) routes to active entity_id on entity_stack
  end_entity_accessibility_frame(entity_id)
    -> if entity_partitions[entity_id] has nodes not stamped in current entity generation,
       mutates AccessibilityTree once to prune only stale nodes in entity_partitions[entity_id]
    -> leaves all sibling retained EntityId partitions untouched

Entity drop (observe_release in MiniApp::open_window / run_multi or UI-kit entity creation):
  clear_accessible_entity(entity_id)
    -> removes entity_partitions[entity_id] and its unshared nodes immediately

Full-frame capture sweep (visual_capture):
  begin_accessibility_frame() -> render -> end_accessibility_frame()
```

## `gpui-px::acoustics` export and ARIA summary mapping { #acoustics-model }

| Struct | `to_svg()` default size | `to_svg_with_options` composition | `accessibility_summary().chart_type` | Scales (`x`, `y`) |
| :--- | :--- | :--- | :--- | :--- |
| `BodePlot` | `StaticSvgOptions::default()` | 3 stacked `line` sub-plots (`|H|`, `Phase`, `Group delay` + optional `1/f` threshold) | `"bode"` | `Log`, `Linear` |
| `CsdWaterfallChart` | `StaticSvgOptions::default()` | Multi-series `line` SVG over `frequencies_hz` and `slices_db` | `"csd-waterfall"` | `Log`, `Linear` |
| `WaveletDecayChart` | `StaticSvgOptions::default()` | `heatmap` SVG over `times_ms` and `frequencies_hz` | `"wavelet-decay"` | `Linear`, `Log` |
| `CampbellDiagram` | `StaticSvgOptions::default()` | `heatmap` SVG over `rpms` and `frequencies_hz` plus harmonic order overlay lines | `"campbell"` | `Linear`, `Linear` |
| `MultiTierOverlay` | `StaticSvgOptions::default()` | 2 stacked `line` sub-plots (SPL overlay + `delta_db_series` tolerance corridor) | `"multi-tier-overlay"` | `Log`, `Linear` |
| `DirectivitySonogram` | `StaticSvgOptions::new(self.width, self.height)` | `heatmap` or `contour` or `isoline` SVG over log frequency and angle | `"directivity-sonogram"` | `Log`, `Linear` |

## Custom LUT uniform and shader binding contract { #shader-lut-model }

`ColorScale::sample_lut_rgba_f32(&self)` returns a 256-entry RGBA float array (`256 x [f32, 4]`) by sampling `self.map(f64::from(i) / 255.0)` for `i in 0..256` into `[0.0, 1.0]` channels, cached in `MeshPlotState` / `VelloColorScaleKey` so `mesh_plot_chart.rs` allocates zero bytes per frame when the color scale is unchanged. `MeshColorConfig` adds `pub custom_lut: Option<Arc<MeshColorLut>>` (`256`-entry RGBA float array, defaulting to `None`).

| Backend / shader | LUT resource binding | Selection condition | Uniformity / fallback rule |
| :--- | :--- | :--- | :--- |
| `WgpuMeshRenderer` (`MESH_WGSL`) | `@group(0) @binding(2) var lut_texture: texture_1d<f32>` (`Rgba8Unorm`, 256x1) + `@binding(3) var lut_sampler: sampler` | `uniforms.range.z < 0.0` (set to `-1.0` when `custom_lut.is_some()`) | Compute `let safe_t = select(0.0, clamp((value - min_v) / span, 0.0, 1.0), finite(value));` and sample `(safe_t * 255.0 + 0.5) / 256.0` before `if (!finite(value)) { discard; }` for Naga uniform control flow and NaN-free texel-center lookup. |
| `WgpuMesh3DRenderer` (`MESH_3D_WGSL`) | `@group(0) @binding(2) var lut_texture: texture_1d<f32>` (`Rgba8Unorm`, 256x1) + `@binding(3) var lut_sampler: sampler` | `uniforms.params.x < 0.0` (set to `-1.0` when `custom_lut.is_some()`) | Compute `safe_t` and sample `(safe_t * 255.0 + 0.5) / 256.0` before `if (!finite(input.value)) { discard; }`. |
| `MetalMeshRenderer` (`MESH_MSL`) | `const device float4* lut [[buffer(2)]]` (non-null 3-slot `MTLBuffer` ring, `FIELD_RING_SLOTS = 3`) | `uniforms.range.z < 0.0` | Always bind a valid 256-entry ring buffer even when `custom_lut` is `None`; update on LUT change; interpolate across `clamp(t, 0.0f, 1.0f) * 255.0f`. |
| `MetalMeshRenderer` (`MESH_3D_MSL`) | `const device float4* lut [[buffer(3)]]` (non-null 3-slot `MTLBuffer` ring, `FIELD_RING_SLOTS = 3`) | `uniforms.params.x < 0.0` | Always bind a valid 256-entry ring buffer even when `custom_lut` is `None`; update on LUT change; interpolate across `clamp(t, 0.0f, 1.0f) * 255.0f`. |
| CPU software fallback (`offscreen.rs`) | `state.color.custom_lut.as_deref()` | `Some(lut)` | Linear interpolation of `lut` entries into `[u8; 3]`. |

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the accessibility tree and snapshot model in `gpui-ui-kit`. | [`AccessibilityTree` entity and frame state machine](#aria-state-model) |
| <a id="glossary-cpu"></a>**CPU** | Central Processing Unit, executing the software offscreen mesh rasterizer fallback. | [Custom LUT uniform and shader binding contract](#shader-lut-model) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA texture or buffer sampled by mesh shaders. | [Custom LUT uniform and shader binding contract](#shader-lut-model) |
| <a id="glossary-msl"></a>**MSL** | Metal Shading Language, used by `gpui-d3rs` native macOS Metal mesh pipelines. | [Custom LUT uniform and shader binding contract](#shader-lut-model) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders. | [`gpui-px::acoustics` export and ARIA summary mapping](#acoustics-model) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used by portable `wgpu` mesh shaders. | [Custom LUT uniform and shader binding contract](#shader-lut-model) |
