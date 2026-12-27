# Public API and component contracts: Partition 004

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Partition:** `004-ui-kit-and-audio`

## UI component library contract (`gpui-ui-kit`) { #ui-kit-contract }

`crates/gpui-ui-kit` (`0.12.2`, `publish = false`) declares `#![forbid(unsafe_code)]`, `#![recursion_limit = "8192"]`, default feature `vello = ["gpui-d3rs/vello-gpui"]`, and `bench = []` (which exposes `pub mod edit_state` and enables allocation-contract tests and Criterion benchmarks). It re-exports `ComponentTheme`, `ComponentBuilder`, `FormField`, and `ComponentVariant` from `gpui-ui-kit-macros`, plus `DesignExt`, `DesignSystem`, and `DesignSystemState` from `gpui-design` and `layout_builder` from `gpui-builder`.

### Accessibility, focus, theming, i18n, and animation primitives { #ui-kit-infra }

```rust
// Accessibility (crates/gpui-ui-kit/src/accessibility.rs)
pub const ACCESSIBILITY_BRIDGE_SCHEMA_VERSION: u32 = 1;
pub const ACCESSIBILITY_BRIDGE_REPORT_TYPE: &str = "gpui-ui-kit-accessibility-bridge";
pub const ACCESSIBILITY_ADAPTER_SCHEMA_VERSION: u32 = 1;
pub const ACCESSIBILITY_ADAPTER_REPORT_TYPE: &str = "gpui-ui-kit-native-accessibility-adapter";
pub const ACCESSIBILITY_READINESS_SCHEMA_VERSION: u32 = 1;
pub const ACCESSIBILITY_READINESS_REPORT_TYPE: &str = "gpui-ui-kit-accessibility-readiness";

pub struct AriaProps {
    pub role: AriaRole,
    pub description: Option<SharedString>,
    pub states: SmallVec<[AriaState; 4]>,
    pub live: Option<AriaLive>,
    pub level: Option<u8>,
    pub value_now: Option<f64>,
    pub value_min: Option<f64>,
    pub value_max: Option<f64>,
    pub value_text: Option<SharedString>,
}

pub fn apply_native_accessibility(
    element: Stateful<Div>,
    label: impl Into<SharedString>,
    props: &AriaProps,
) -> Stateful<Div>;

impl AccessibilityTree {
    pub fn new() -> Self; // MAX_ACCESSIBILITY_TREE_NODES = 4096
    pub fn register(&mut self, node: AccessibilityNode);
    pub fn register_for_entity(&mut self, entity_id: EntityId, node: AccessibilityNode);
    pub fn clear_entity(&mut self, entity_id: EntityId);
    pub fn needs_register(&self, node: &AccessibilityNode) -> bool;
    pub fn begin_frame(&mut self);
    pub fn end_frame(&mut self);
    pub fn to_bridge_snapshot(&self) -> AccessibilityBridgeSnapshot;
    pub fn to_bridge_snapshot_for_window(&self, window: &Window, cx: &App) -> AccessibilityBridgeSnapshot;
    pub fn apply_snapshot(&mut self, next: Vec<AccessibilityNode>) -> Vec<CollectionPatch<String>>;
}

pub const fn accessibility_readiness_report() -> AccessibilityReadinessReport;
pub fn diff_accessibility_nodes(old: &[AccessibilityNode], new: &[AccessibilityNode]) -> Vec<CollectionPatch<String>>;

// Focus (crates/gpui-ui-kit/src/focus.rs)
pub const FOCUS_INTEGRATION_SCHEMA_VERSION: u32 = 1;
pub const FOCUS_INTEGRATION_REPORT_TYPE: &str = "gpui-ui-kit-focus-integration";
pub const fn focus_integration_report() -> FocusIntegrationReport;

// Theme, i18n, and closed-form spring physics
impl ThemeState {
    pub fn set_variant(&mut self, variant: ThemeVariant); // no-op when unchanged
    pub fn set_follow_system(&mut self, follow: bool);
    pub fn apply_system_appearance(&mut self, system_dark: bool);
}

impl Spring {
    pub fn new(stiffness: f32, damping: f32, mass: f32) -> Self;
    pub fn with_damping_ratio(stiffness: f32, damping_ratio: f32, mass: f32) -> Self;
    pub fn step(&self, current: f32, target: f32, velocity: f32, dt: f32) -> (f32, f32);
    pub fn is_settled(&self, current: f32, target: f32, velocity: f32, threshold: f32) -> bool;
}
```

### Data, editor, Markdown, workflow, Scene2D, and QR contracts { #ui-kit-engines }

```rust
// Table virtualization & keyed identity (crates/gpui-ui-kit/src/table.rs)
impl<T: 'static> Table<T> {
    pub fn new(id: impl Into<ElementId>, rows: Vec<T>) -> Self;
    pub fn with_shared_rows(id: impl Into<ElementId>, rows: Arc<[T]>) -> Self;
    pub fn keyed_by(self, key: impl Fn(&T) -> u64 + 'static) -> Self;
    pub fn virtual_window(self, window: DataVirtualWindow) -> Self;
    pub fn on_resize(self, handler: impl Fn(&SharedString, Pixels, &mut Window, &mut App) + 'static) -> Self;
}

// Input & NumberInput thread-local cleanup (crates/gpui-ui-kit/src/{input,number_input}.rs)
pub fn cleanup_input_state(id: &ElementId);
pub fn cleanup_stale_input_states<S: std::hash::BuildHasher>(retained_ids: &HashSet<ElementId, S>);
pub fn clear_all_input_states();
pub fn input_state_count() -> (usize, usize, usize);
pub fn is_input_editing() -> bool;
pub fn cleanup_number_input_state(id: &ElementId);
pub fn is_number_input_editing() -> bool;

// Virtualized TextEditor / CodeEditor & Syntax (crates/gpui-ui-kit/src/{text_editor/,syntax/})
pub struct TextRope { /* Arc-shared B-tree rope: byte/char/UTF-16/line summaries */ }
pub struct TextEditorState { /* Entity state + EntityInputHandler */ }
pub struct TextEditor { /* RenderOnce presenter */ }
pub struct CodeEditor { /* Code-mode preset over TextEditor */ }
pub struct LineState(pub u16);
pub struct LineStateLexer;

// Single-pass Markdown, math, Mermaid, and O(tail) streaming (crates/gpui-ui-kit/src/markdown/)
impl MarkdownDocument {
    pub fn parse(source: &str) -> Self; // single-pass pulldown-cmark 0.13 document parser
}
pub fn parse_markdown(source: &str) -> Vec<MarkdownBlock>; // legacy block parser
pub fn parse_math(latex: &str) -> MathNode;
pub fn parse_mermaid(source: &str) -> Result<MermaidDiagram, MermaidError>;
pub fn render_mermaid_scene(source: &str, palette: &MermaidPalette) -> Result<Scene2DScene, MermaidError>;
pub fn build_mermaid_scene(diagram: &MermaidDiagram, palette: &MermaidPalette) -> Result<Scene2DScene, MermaidError>;
pub fn toggle_markdown_task(source: &str, task_index: usize, checked: bool) -> String;
impl MarkdownStreamBuffer {
    pub fn new() -> Self;
    pub fn with_source(source: impl Into<String>) -> Self;
    pub fn push_chunk(&mut self, chunk: &str);
    pub fn document(&self) -> Arc<MarkdownDocument>;
    pub fn clear(&mut self);
}

// Bounded QR encoding (crates/gpui-ui-kit/src/qr.rs)
pub struct QrCodeLimits {
    pub max_input_bytes: usize, // default 4096
    pub max_modules: usize,     // default 177
}
pub enum QrCodeError {
    InputTooLarge { limit: usize, actual: usize },
    MatrixTooLarge { limit: usize, actual: usize },
    Cancelled,
}
```

## Procedural macro contract (`gpui-ui-kit-macros`) { #macros-contract }

`crates/gpui-ui-kit-macros` (`0.12.0`, `proc-macro = true`, `publish = false`) declares `#![forbid(unsafe_code)]` and depends only on `gpui-layout-expr`, `proc-macro2`, `quote`, and `syn`. It exposes four derive macros and one function-like macro:

```rust
#[proc_macro_derive(ComponentTheme, attributes(theme, theme_path, gpui_path))]
pub fn derive_component_theme(input: TokenStream) -> TokenStream;
// Emits: impl Default, impl From<&Theme>, pub const THEME_SOURCES: &'static [&'static str]

#[proc_macro_derive(ComponentBuilder, attributes(field, builder))]
pub fn derive_component_builder(input: TokenStream) -> TokenStream;
// Emits: constructor, chainable setters, pub const __PROP_DOCS_JSON: &'static str

#[proc_macro_derive(FormField, attributes(field, builder))]
pub fn derive_form_field(input: TokenStream) -> TokenStream;
// Alias of ComponentBuilder for form widgets

#[proc_macro_derive(ComponentVariant, attributes(variant))]
pub fn derive_component_variant(input: TokenStream) -> TokenStream;
// Emits: ALL, all(), variant_count(), as_str(), is_default_variant(), Display, FromStr

#[proc_macro]
pub fn layout(input: TokenStream) -> TokenStream;
// Token DSL grammar: V, H, B, I, Tx, Hd, D with #id, .modifier, "payload", [attrs], *N, { children }
```

Validation in `layout!` delegates to `gpui_layout_expr::validate_layout` and rejects repeating roots (`root.repeat != 1`), duplicate explicit IDs, and unknown components, modifiers, or attributes at compile time. Anonymous `V`/`H` stacks omit `.id(...)` so they avoid unnecessary stateful wrapper overhead.

## Audio control, metering, and auralization contract (`gpui-audio-kit`) { #audio-kit-contract }

`crates/gpui-audio-kit` (`0.12.1`, `publish = false`) declares `#![forbid(unsafe_code)]` and layers audio widgets, realtime lock-free metering, and loudspeaker auralization on top of `gpui-ui-kit`, `gpui-d3rs`, `gpui-design`, and `web-time`. Default feature `vello = ["gpui-d3rs/vello-gpui", "gpui-d3rs/vello-metal"]` enables GPU-accelerated rendering with `renderer_2d` / `vello_backend` overrides and Legacy fallback when disabled.

```rust
// Controls & audio design tokens
pub struct Potentiometer { /* linear/log rotary control, Vello/Legacy, AudioAccessibilitySummary */ }
pub struct VerticalSlider { /* channel fader with optional peak marker & tick marks */ }
pub struct VolumeKnob { /* monitor volume percentage knob with mute state */ }
pub struct AudioDesignTokens { /* knob, fader, meter, spectrum, toggle, spacing, animation tokens */ }
pub trait AudioToggleExt {
    fn design_tokens(self, tokens: &AudioDesignTokens) -> Self;
}
impl AudioToggleExt for gpui_ui_kit::Toggle { /* maps toggle_variant 0..=3 */ }

// Realtime lock-free triple-buffered meter FIFO (crates/gpui-audio-kit/src/spectrum/meter_fifo.rs)
impl MeterFifo {
    pub fn new(channels: usize) -> Self;
    pub fn channels(&self) -> usize;
    pub fn push_frame(&self, frame: &[f32]); // lock-free, 0 allocs, zeroes trailing slots
    pub fn snapshot(&self, out: &mut Vec<f32>) -> bool;
    pub fn snapshot_shared(&self, scratch: &mut Vec<f32>) -> Arc<[f32]>;
}

// Meter ballistics & logarithmic spectrum
impl MeterData {
    pub fn new(channels: usize) -> Self;
    pub fn new_db(channels: usize, floor_db: f32) -> Self;
    pub fn update_from_fifo(&mut self, fifo: &MeterFifo, scratch: &mut Vec<f32>, smoothing: f32) -> bool;
    pub fn update(&mut self, new_levels: &[f32], smoothing: f32);
    pub fn update_with_dt(
        &mut self,
        new_levels: &[f32],
        dt_secs: f32,
        attack_tau_secs: f32,
        release_tau_secs: f32,
        peak_fall_per_sec: f32,
    );
}

// Loudspeaker auralization (crates/gpui-audio-kit/src/auralization.rs)
pub const BASE_HOP_SAMPLES: usize = 64;
pub const MAX_IR_TAPS: usize = 192_000;
pub enum AuralizationSlot { Dry, SlotA, SlotB, Measured }
pub enum AuralizationError {
    InvalidIrLength(usize),
    InvalidSampleRate(u32),
    NonFiniteSample,
    ChannelLengthMismatch { left: usize, right: usize },
    ReadOnlySlot(AuralizationSlot),
}
pub struct GardnerConvolver { /* non-uniform partitioned stereo convolver */ }
pub struct AuralizationDeck { /* 4-slot LUFS-matched crossfading deck */ }
pub fn measure_lufs_i(left: &[f32], right: &[f32], sample_rate_hz: u32) -> f64;
pub fn lufs_match_gain(slot_lufs: f64, target_lufs: f64) -> f32;
```

Versioned release-QA report schemas and crate feature matrices appear in [Annex A](#annex-a-report-schemas) and [Annex B](#annex-b-feature-matrix).

---

## Annex A: Release-QA report schemas in Partition 004 { #annex-a-report-schemas }

| Report accessor | Crate | `report_type` constant | `schema_version` | Readiness check |
| :--- | :--- | :--- | :---: | :--- |
| `accessibility_readiness_report()` | `gpui-ui-kit` | `gpui-ui-kit-accessibility-readiness` | `1` | `all_release_ready()` (`false` until screen-reader QA) |
| `AccessibilityTree::to_bridge_snapshot()` | `gpui-ui-kit` | `gpui-ui-kit-accessibility-bridge` | `1` | `all_nodes_named()` / `blocking_entries()` |
| `AccessibilityBridgeSnapshot::to_native_adapter_payload()` | `gpui-ui-kit` | `gpui-ui-kit-native-accessibility-adapter` | `1` | `Result<NativeAccessibilityAdapterPayload, NativeAccessibilityAdapterError>` |
| `focus_integration_report()` | `gpui-ui-kit` | `gpui-ui-kit-focus-integration` | `1` | `all_release_ready()` (`false` until native bridge) |
| `component_behavior_report()` | `gpui-ui-kit` | `gpui-ui-kit-component-behavior-matrix` | `1` | `all_release_ready()` / `blocking_entries()` |
| `security_surface_report()` | `gpui-ui-kit` | `gpui-ui-kit-security-surface` | `1` | `all_release_ready()` (`true`, 3 bounded surfaces) |
| `ui_kit_visual_regression_manifest()` | `gpui-ui-kit` | `gpui-ui-kit-visual-regression-manifest` | `1` | `validate_unique_capture_ids()` & `capture_count() == expected_capture_count()` |
| `audio_automation_pattern_report()` | `gpui-audio-kit` | `gpui-audio-kit-automation-patterns` | `1` | `blocking_entries().is_empty()` & `validate_unique_ids()` |
| `audio_visual_regression_manifest()` | `gpui-audio-kit` | `gpui-audio-kit-visual-regression-manifest` | `1` | `validate_unique_capture_ids()` & `capture_count() == expected_capture_count()` |

## Annex B: Crate feature and dependency matrix { #annex-b-feature-matrix }

| Crate | Version (`HEAD`) | `publish` | Default features | Key opt-in / pass-through features | Platform-gated dependencies |
| :--- | :---: | :---: | :--- | :--- | :--- |
| `gpui-ui-kit` | `0.12.2` | `false` | `["vello"]` | `vello` (`gpui-d3rs/vello-gpui`), `bench`, workspace pass-throughs (`autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `spinorama`, `tokio`, `urlencoding`) | `smol` gated under `cfg(not(target_family = "wasm"))`; `block2`/`objc` dev-deps gated to `macOS` |
| `gpui-ui-kit-macros` | `0.12.0` | `false` | `[]` | Workspace pass-throughs (`autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `showcase`, `spinorama`, `tokio`, `urlencoding`) | None (pure proc-macro crate over `gpui-layout-expr`, `syn`, `quote`, `proc-macro2`) |
| `gpui-audio-kit` | `0.12.1` | `false` | `["vello"]` | `vello` (`gpui-d3rs/vello-gpui`, `gpui-d3rs/vello-metal`), workspace pass-throughs (`autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `showcase`, `spinorama`, `tokio`, `urlencoding`) | `criterion` dev-dep gated under `cfg(not(target_family = "wasm"))` |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications metadata taxonomy modeled by `AriaRole`, `AriaState`, and `AriaProps`. | [Accessibility, focus, theming, i18n, and animation primitives](#ui-kit-infra) |
| <a id="glossary-dsl"></a>**DSL** | Domain-Specific Language, referring to the compile-time `layout! { ... }` token grammar. | [Procedural macro contract (`gpui-ui-kit-macros`)](#macros-contract) |
| <a id="glossary-fifo"></a>**FIFO** | First-In, First-Out, referring to both `AccessibilityTree` eviction and the `MeterFifo` realtime frame store. | [Audio control, metering, and auralization contract (`gpui-audio-kit`)](#audio-kit-contract) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored from Zed via `sotf-3rdparties`. | [UI component library contract (`gpui-ui-kit`)](#ui-kit-contract) |
| <a id="glossary-lufs"></a>**LUFS** | Loudness Units relative to Full Scale, used by `AuralizationDeck` for level-matched auditioning. | [Audio control, metering, and auralization contract (`gpui-audio-kit`)](#audio-kit-contract) |
