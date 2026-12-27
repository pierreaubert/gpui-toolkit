# Public API and runtime contracts: Partition 003

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Partition:** `003-layout-text-input`

## Layout expressions contract (`gpui-layout-expr`) { #layout-expr-contract }

`crates/gpui-layout-expr` declares `#![forbid(unsafe_code)]`, has zero Cargo dependencies, and ships with `publish = true` for `crates.io` wave 1. It defines the shared Abstract Syntax Tree ([AST](#glossary-ast)), parser, custom alias registry, validator, and iterative canonicalizer for Expression Layout Language ([XLE](#glossary-xle)) strings. Full component registry rules appear in [Annex A](#annex-a-xle-registry).

```rust
pub const MAX_EXPANDED_NODES: usize = 4096;
pub const MAX_INPUT_BYTES: usize = 256 * 1024;
pub const GRAMMAR: &str = "...";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutNode {
    pub name: String,
    pub id: Option<String>,
    pub modifier: Option<String>,
    pub payload: Option<String>,
    pub attrs: Vec<LayoutAttr>,
    pub repeat: usize,
    pub children: Vec<LayoutNode>,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutAttr {
    pub key: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError { pub offset: usize, pub column: usize, pub message: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError { pub offset: usize, pub message: String }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind { VStack, HStack, Button, Input, Text, Heading, Div }
impl ComponentKind { pub fn canonical_name(self) -> &'static str; }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomComponent { pub name: String, pub base: ComponentKind, pub modifier: Option<String> }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomRegistryError { pub message: String }

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomComponents { /* private */ }
impl CustomComponents {
    pub fn new(specs: Vec<CustomComponent>) -> Result<Self, CustomRegistryError>;
    pub fn empty() -> Self;
    pub fn get(&self, name: &str) -> Option<&CustomComponent>;
    pub fn names(&self) -> Vec<String>;
    pub fn is_empty(&self) -> bool;
    pub fn len(&self) -> usize;
}

pub fn parse_layout(text: &str) -> Result<Vec<LayoutNode>, ParseError>;
pub fn column_for_offset(text: &str, offset: usize) -> usize;
pub fn validate_layout(nodes: &[LayoutNode]) -> Result<(), ValidationError>;
pub fn resolve_layout(nodes: &[LayoutNode], customs: &CustomComponents) -> Result<Vec<LayoutNode>, ValidationError>;
pub fn validate_layout_with(nodes: &[LayoutNode], customs: &CustomComponents) -> Result<(), ValidationError>;
pub fn canonical_layout(nodes: &[LayoutNode]) -> String;
pub fn layout_node_count(nodes: &[LayoutNode]) -> usize;
pub fn explicit_layout_ids(nodes: &[LayoutNode]) -> std::collections::HashSet<String>;

pub fn component_kind(name: &str) -> Option<ComponentKind>;
pub fn button_variant_ident(modifier: &str) -> Option<&'static str>;
pub fn heading_level_ident(level: &str) -> Option<&'static str>;
pub fn text_weight_ident(weight: &str) -> Option<&'static str>;
pub fn text_size_ident(size: &str) -> Option<&'static str>;
pub fn stack_spacing_ident(spacing: &str) -> Option<&'static str>;
pub fn gap_spacing_ident(attr: &str) -> Option<&'static str>;
pub fn stack_spacing_of(node: &LayoutNode) -> Option<&'static str>;
pub fn heading_level_of(node: &LayoutNode) -> &'static str;
```

## Constraint layout solver contract (`gpui-builder`) { #builder-contract }

`crates/gpui-builder` declares `#![forbid(unsafe_code)]` and `publish = false` (deferred registry wave). Default features depend only on `gpui-pretext` and `serde`, while `gpui`, `gpui-design`, and native platform backends are gated behind `feature = "showcase"` for the `layout-showcase` binary.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis { Horizontal, Vertical }
impl Axis { pub fn cross(self) -> Self; }

#[derive(Clone, Copy)]
pub enum Sizing<'a> {
    Fixed(f32),
    Fractional { initial: f32, min: f32, max: f32 },
    Flex { min: f32, weight: f32 },
    Text { text: &'a str, measure: &'a dyn TextMeasure, line_height: f32, min: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayTier<'a> { pub name: &'a str, pub min_size: f32 }

#[derive(Debug, Clone, Copy)]
pub struct SlotNode<'a> {
    pub id: &'a str,
    pub sizing: Sizing<'a>,
    pub priority: f32,
    pub collapsible: bool,
    pub display_tiers: &'a [DisplayTier<'a>],
    pub collapse_label: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct ContainerNode<'a> {
    pub id: &'a str,
    pub axis: Axis,
    pub auto_axis: Option<f32>,
    pub sizing: Sizing<'a>,
    pub children: &'a [LayoutNode<'a>],
    pub divider_size: f32,
}

#[derive(Debug, Clone, Copy)]
pub enum LayoutNode<'a> { Slot(SlotNode<'a>), Container(ContainerNode<'a>) }

pub struct LayoutPreferences<'a> { /* O(1) ratio & collapse maps */ }
pub struct TextMeasureCacheStats {
    pub retained_bytes: usize,
    pub high_water_bytes: usize,
    pub evictions: u64,
}
pub struct TextMeasureCache { /* 4 MiB ClockMap vertical/horizontal text cache */ }
impl TextMeasureCache {
    pub fn new() -> Self;
    pub fn clear(&mut self);
    pub fn trim(&mut self);
    pub fn stats(&self) -> TextMeasureCacheStats;
}

// Primary solvers (prefer RetainedLayoutSolver / solve_tree_into on frame-rate paths)
pub fn solve<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>) -> SolvedNode<'a>;
pub fn solve_with_cache<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>, cache: Rc<RefCell<TextMeasureCache>>) -> SolvedNode<'a>;
pub fn solve_tree<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>) -> SolvedTree<'a>;
pub fn solve_tree_with_cache<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>, cache: Rc<RefCell<TextMeasureCache>>) -> SolvedTree<'a>;
pub fn solve_tree_into<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>, target: &mut SolvedTree<'a>);
pub fn solve_tree_into_with_cache<'a>(root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>, cache: Rc<RefCell<TextMeasureCache>>, target: &mut SolvedTree<'a>);

pub struct RetainedLayoutSolver<'a> { /* Rc<RefCell<TextMeasureCache>> + SolvedTree<'a> */ }
impl<'a> RetainedLayoutSolver<'a> {
    pub fn new() -> Self;
    pub fn with_capacity(node_capacity: usize) -> Self;
    pub fn with_cache(cache: Rc<RefCell<TextMeasureCache>>) -> Self;
    pub fn solve(&mut self, root: &LayoutNode<'a>, width: f32, height: f32, prefs: &LayoutPreferences<'a>) -> &SolvedTree<'a>;
    pub fn tree(&self) -> &SolvedTree<'a>;
    pub fn into_tree(self) -> SolvedTree<'a>;
}

// Validation, state, inspection, snapshots, accessibility, plugin compat & chassis, reports
pub fn validate_layout(root: &LayoutNode<'_>) -> LayoutValidationReport;
pub fn inspect_layout(root: &LayoutNode<'_>) -> LayoutInspection;
pub fn inspect_solved(solved: &SolvedNode<'_>) -> SolvedInspection;
pub fn solve_snapshot_matrix<'a>(root: &LayoutNode<'a>, viewports: &[LayoutViewport<'a>], prefs: &LayoutPreferences<'a>) -> LayoutSnapshotMatrix<'a>;
pub fn accessibility_tree_from_solved(solved: &SolvedNode<'_>, metadata: &[(&str, AccessibilityMetadata<'_>)]) -> AccessibilityTree;
pub fn plugin_adaptations(solved: &SolvedNode<'_>, thresholds: &PluginLayoutThresholds) -> PluginAdaptations;
pub fn benchmark_report() -> BenchmarkReport;
pub fn benchmark_cases() -> &'static [BenchmarkCase];
// Also exports: LayoutState, LayoutAction, LayoutPreferenceSnapshot, LayoutStoryCatalog,
// VisualRegressionManifest, ChassisLayout (solve / solve_into), PluginLayoutTree, solve_layout! macro.
```

## Multiline text measurement and line breaking contract (`gpui-pretext`) { #pretext-contract }

`crates/gpui-pretext` declares `#![forbid(unsafe_code)]`, has zero GPU-accelerated User Interface ([GPUI](#glossary-gpui)) dependencies, uses `unicode-segmentation`, `unicode-bidi`, and `hashbrown`, targets native and WebAssembly ([WASM](#glossary-wasm)) platforms, and sets `publish = false` pending wave-1 `gpui-profiler` publication.

```rust
pub const DEFAULT_MEASURE_CACHE_CAPACITY: usize = 4096;
pub const DEFAULT_MEASURE_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_RETAINED_METRIC_SCRATCH_BYTES: usize = 64 * 1024;

pub trait TextMeasure {
    fn measure_width(&self, text: &str) -> f64;
    fn cache_key(&self) -> u64; // default: self address
    fn cache_key_is_stable(&self) -> bool; // default: false
    fn shape_run(&self, _text: &str) -> Option<ShapedRun>; // default: None
}

pub fn shape_run(text: &str, measure: &dyn TextMeasure) -> ShapedRun;
pub fn retained_measurement_scratch_bytes() -> usize;
pub fn trim_measurement_scratch();

pub struct MeasureCache { /* intrusive Clock ring over HashTable<u32> + Vec<CacheSlot> */ }
impl MeasureCache {
    pub fn new() -> Self;
    pub fn with_capacity(capacity: usize) -> Self;
    pub fn with_budgets(capacity: usize, max_bytes: usize) -> Self;
    pub fn bound_to(measure: &dyn TextMeasure) -> Self;
    pub fn bound_to_with_budgets(measure: &dyn TextMeasure, capacity: usize, max_bytes: usize) -> Self;
    pub fn rebind(&mut self, measure: &dyn TextMeasure);
    pub fn scope<'a>(&'a mut self, measure: &'a dyn TextMeasure) -> MeasurementSession<'a>;
    pub fn stats(&self) -> MeasureCacheStats;
    pub fn clear(&mut self);
    pub fn trim(&mut self);
    pub fn get_segment_metrics(&mut self, seg: &str, measure: &dyn TextMeasure) -> SegmentMetrics;
    pub fn get_width(&mut self, seg: &str, measure: &dyn TextMeasure) -> f64;
    pub fn get_grapheme_widths(&mut self, seg: &str, measure: &dyn TextMeasure) -> Option<Arc<[f64]>>;
    pub fn get_grapheme_prefix_widths(&mut self, seg: &str, measure: &dyn TextMeasure) -> Option<Arc<[f64]>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpaceMode { Normal, PreWrap }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentBreakKind { Text, Space, PreservedSpace, Tab, Glue, ZeroWidthBreak, SoftHyphen, HardBreak }

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LineBreakStrategy { #[default] Greedy, Optimal }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextBudget { pub max_input_bytes: usize, pub max_graphemes: usize, pub max_segments: usize }
// Default: 16 MiB bytes, 4_000_000 graphemes, 1_000_000 segments

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPrepareError {
    InputBytesExceeded { limit: usize, actual: usize },
    GraphemesExceeded { limit: usize, actual: usize },
    SegmentsExceeded { limit: usize, actual: usize },
    Cancelled,
}

// Prepare phase
pub fn prepare(text: &str, measure: &dyn TextMeasure, profile: &EngineProfile, options: &PrepareOptions) -> PreparedText;
pub fn prepare_with_cache(text: &str, measure: &dyn TextMeasure, profile: &EngineProfile, options: &PrepareOptions, cache: &mut MeasureCache) -> PreparedText;
pub fn prepare_lazy(text: &str, measure: Arc<dyn TextMeasure>, profile: &EngineProfile, options: &PrepareOptions) -> PreparedText;
pub fn prepare_for_min_width(text: &str, measure: &dyn TextMeasure, profile: &EngineProfile, options: &PrepareOptions, min_width: f64) -> PreparedText;
pub fn prepare_with_budget(text: &str, measure: &dyn TextMeasure, profile: &EngineProfile, options: &PrepareOptions, budget: TextBudget) -> Result<PreparedText, TextPrepareError>;
pub fn prepare_with_budget_and_cancel<F: FnMut() -> bool>(text: &str, measure: &dyn TextMeasure, profile: &EngineProfile, options: &PrepareOptions, budget: TextBudget, cancelled: F) -> Result<PreparedText, TextPrepareError>;
// Matching `prepare_with_segments*` family returns `PreparedTextWithSegments` (plus `profile_prepare`).

// Layout phase
pub fn layout(prepared: &PreparedText, max_width: f64, line_height: f64, profile: &EngineProfile) -> LayoutResult;
pub fn layout_with_lines<'a>(prepared: &'a PreparedTextWithSegments, max_width: f64, line_height: f64, profile: &EngineProfile) -> LayoutLinesResult<'a>;
pub fn layout_optimal(prepared: &PreparedText, max_width: f64, line_height: f64, profile: &EngineProfile, params: &KnuthPlassParams) -> LayoutResult;
pub fn layout_with_lines_optimal<'a>(prepared: &'a PreparedTextWithSegments, max_width: f64, line_height: f64, profile: &EngineProfile, params: &KnuthPlassParams) -> LayoutLinesResult<'a>;
pub fn layout_with_strategy(prepared: &PreparedText, max_width: f64, line_height: f64, profile: &EngineProfile, strategy: LineBreakStrategy, params: &KnuthPlassParams) -> LayoutResult;
pub fn layout_with_lines_and_strategy<'a>(prepared: &'a PreparedTextWithSegments, max_width: f64, line_height: f64, profile: &EngineProfile, strategy: LineBreakStrategy, params: &KnuthPlassParams) -> LayoutLinesResult<'a>;
pub fn layout_next_line<'a>(prepared: &'a PreparedTextWithSegments, start: LayoutCursor, max_width: f64, profile: &EngineProfile) -> Option<LayoutLine<'a>>;
pub fn walk_line_ranges(prepared: &PreparedTextWithSegments, max_width: f64, profile: &EngineProfile, on_line: impl FnMut(&LayoutLineRange)) -> usize;
pub fn walk_line_ranges_optimal(prepared: &PreparedTextWithSegments, max_width: f64, profile: &EngineProfile, params: &KnuthPlassParams, on_line: impl FnMut(&LayoutLineRange)) -> usize;

// Bidi, rich text, variable fonts, and versioned QA reports
pub fn bidi::compute_segment_levels(normalized: &str, seg_starts: &[usize]) -> Option<Vec<i8>>;
pub fn parse_inline_markdown(input: &str) -> Vec<RichTextSpan<'_>>;
pub fn accessibility_runs_for_spans<'a>(spans: &[RichTextSpan<'a>]) -> Vec<AccessibleTextRun<'a>>;
pub fn language_support_report() -> LanguageSupportReport;
pub fn locale_golden_report() -> LocaleGoldenReport;
pub fn benchmark_baseline_report() -> BenchmarkBaselineReport;
```

## Keybinding presets and discovery contract (`gpui-keybinding`) { #keybinding-contract }

`crates/gpui-keybinding` declares `#![forbid(unsafe_code)]`, sets `publish = false` (source-beta), and depends on `gpui`, `serde`, and `serde_json`. `KeybindingRegistry` is single-thread UI-affine (`!Sync`) and backs cached discovery queries with `Rc<[T]>` slices. Cache budgets and Python surface dispositions appear in [Annex B](#annex-b-caps-and-caches) and [Annex C](#annex-c-reports-and-parity).

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum KeymapPreset { #[default] Default, Vim, Emacs, VSCode }
impl KeymapPreset {
    pub fn name(&self) -> &'static str;
    pub fn description(&self) -> &'static str;
    pub fn next(&self) -> Self;
    pub fn all() -> &'static [KeymapPreset];
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeybindingCategory {
    Navigation, Editing, FileOps, Formatting, View, Search, Playback, System, Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentedKeybinding {
    pub key: String,
    pub raw_key_spec: Option<String>,
    pub description: String,
    pub category: KeybindingCategory,
    pub context: Option<String>,
}

pub trait KeybindingProvider {
    fn bindings(&self, preset: KeymapPreset) -> Vec<gpui::KeyBinding>;
    fn documented_bindings(&self, preset: KeymapPreset) -> Vec<DocumentedKeybinding>;
    fn revision(&self) -> u64 { 0 }
}

pub struct KeybindingRegistry { /* providers + revision + 5 RefCell caches */ }
impl KeybindingRegistry {
    pub fn new() -> Self;
    pub fn revision(&self) -> u64;
    pub fn invalidate(&mut self);
    pub fn register(&mut self, provider: impl KeybindingProvider + 'static);
    pub fn get_bindings(&self, preset: KeymapPreset) -> Rc<[gpui::KeyBinding]>;
    pub fn get_documented(&self, preset: KeymapPreset) -> Rc<[DocumentedKeybinding]>;
    pub fn detect_conflicts(&self, preset: KeymapPreset) -> Vec<KeyConflict>;
    pub fn command_palette_entries(&self, preset: KeymapPreset) -> Rc<[CommandPaletteEntry]>;
    pub fn search_command_palette(&self, preset: KeymapPreset, query: &str) -> Vec<CommandPaletteEntry>;
    pub fn search_command_palette_cached(&self, preset: KeymapPreset, query: &str) -> Rc<[CommandPaletteEntry]>;
    pub fn keybinding_hints(&self, preset: KeymapPreset, prefix: &str) -> Vec<KeybindingHint>;
    pub fn keybinding_hints_cached(&self, preset: KeymapPreset, prefix: &str) -> Rc<[KeybindingHint]>;
}

pub const MAX_USER_OVERRIDES_JSON_BYTES: usize = 1024 * 1024;
pub const MAX_USER_OVERRIDES_COUNT: usize = 4096;

pub fn parse_user_overrides(json: &str) -> Result<Vec<DocumentedKeybinding>, serde_json::Error>;
pub fn serialize_user_overrides(bindings: &[DocumentedKeybinding]) -> Result<String, serde_json::Error>;
pub fn apply_user_overrides(base: Vec<DocumentedKeybinding>, overrides: Vec<DocumentedKeybinding>) -> Vec<DocumentedKeybinding>;
pub fn detect_conflicts(bindings: &[DocumentedKeybinding]) -> Vec<KeyConflict>;
pub fn platform_modifier() -> &'static str;
pub fn platform_modifier_symbol() -> &'static str;
pub fn format_key_label(key_spec: &str) -> std::borrow::Cow<'static, str>;

pub fn command_palette_entries(bindings: &[DocumentedKeybinding]) -> Vec<CommandPaletteEntry>;
pub fn search_command_palette(entries: &[CommandPaletteEntry], query: &str) -> Vec<CommandPaletteEntry>;
pub fn search_command_palette_cached(entries: Rc<[CommandPaletteEntry]>, query: &str) -> Rc<[CommandPaletteEntry]>;
pub fn keybinding_hints(bindings: &[DocumentedKeybinding], prefix: &str) -> Vec<KeybindingHint>;
pub fn keybinding_hints_cached(bindings: &[DocumentedKeybinding], prefix: &str) -> Rc<[KeybindingHint]>;
pub fn keybinding_hints_cached_rc(bindings: Rc<[DocumentedKeybinding]>, prefix: &str) -> Rc<[KeybindingHint]>;
pub fn keybinding_hints_cached_with_revision(bindings: &[DocumentedKeybinding], revision: u64, prefix: &str) -> Rc<[KeybindingHint]>;
pub fn clear_discovery_caches();

pub fn navigation_key(action: NavigationAction, preset: KeymapPreset) -> Option<&'static str>;
pub fn navigation_mappings(preset: KeymapPreset) -> &'static [NavigationMapping];
```

---

## Annex A: `gpui-layout-expr` built-in component registry { #annex-a-xle-registry }

| Name | `ComponentKind` | Children | Payload | `#id` | `.modifier` | Allowed `[attrs]` |
| :--- | :--- | :---: | :--- | :--- | :--- | :--- |
| `V` | `VStack` | allowed | rejected | rejected | rejected | `spacing=<none\|xs\|sm\|md\|lg\|xl\|xxl>` or fused `g0`/`g1`/`g2`/`g4`/`g6`/`g8` (at most one) |
| `H` | `HStack` | allowed | rejected | rejected | rejected | `spacing=<none\|xs\|sm\|md\|lg\|xl\|xxl>` or fused `g0`/`g1`/`g2`/`g4`/`g6`/`g8` (at most one) |
| `B` | `Button` | rejected | required (label) | optional (auto if omitted) | optional: `primary`, `secondary`, `destructive`, `ghost`, `outline` | rejected |
| `I` | `Input` | rejected | optional (value) | optional (auto if omitted) | rejected | `label=<v>`, `placeholder=<v>`, `value=<v>` (mutually exclusive with payload) |
| `Tx` | `Text` | rejected | required (text) | rejected | optional: `xs`, `sm`, `md`, `lg`, `xl`, `xxl` | `weight=<light\|normal\|medium\|semibold\|bold>`, `muted` (bare flag) |
| `Hd` | `Heading` | rejected | required (text) | rejected | rejected | `level=<1\|2\|3\|4>` (defaults to `1` / `h1`) |
| `D` | `Div` | allowed | rejected | rejected | rejected | rejected |

## Annex B: Bounds, caps, and cache budgets across Partition 003 { #annex-b-caps-and-caches }

| Crate | Constant / structure | Limit | Eviction / behavior |
| :--- | :--- | :--- | :--- |
| `gpui-layout-expr` | `MAX_INPUT_BYTES` (`parser.rs`) | `256 KiB` | Rejects oversized expressions at entry before scanning or descending |
| `gpui-layout-expr` | `MAX_DEPTH` (`parser.rs`, `validate.rs`, `registry.rs`) | `256` levels | Rejects deeper chains, groups, or programmatic trees with error |
| `gpui-layout-expr` | `MAX_EXPANDED_NODES` | `4096` nodes | Checked arithmetic rejects combinatorial repeats during parse and validate |
| `gpui-builder` | `CHILD_INFO_POOL_CAP` | `16` vectors | Thread-local recursion scratch pool drops excess vectors |
| `gpui-builder` | `MAX_CHASSIS_SCRATCH_CAPACITY` (`CHASSIS_*_SCRATCH`) | `1024` elements | Oversized transient chassis scratch buffers drop on return |
| `gpui-builder` | `FreezeMask` / `FractionalList` / `IndexList` inline threshold | `64` children | Zero heap allocation up to 64 children; `Flex` switches to O(f log f) sort above 64 |
| `gpui-builder` | `TextMeasureCache` (`ClockMap`) | `64` measures, `128` texts/measure, `4 MiB` bytes | Deterministic Second-Chance Clock eviction; ephemeral keys purged per solve |
| `gpui-pretext` | `MeasureCache` default budget (including TLS `PREPARE_MEASURE_CACHE`) | `4096` entries, `4 MiB` bytes | Intrusive O(1) Second-Chance Clock eviction; oversized items unretained; `trim_measurement_scratch()` clears TLS instance |
| `gpui-pretext` | `TextBudget::default()` | `16 MiB` bytes, `4,000,000` graphemes, `1,000,000` segments | Incremental checks abort normalization and segmentation early; returns `TextPrepareError` on exceeded limits or cancellation |
| `gpui-pretext` | `KpItemCacheStore` | `256` entries, `1 MiB` bytes | FIFO eviction per prepared text; oversized slices unretained |
| `gpui-pretext` | TLS scratch caps (`GRAPHEME`, `WIDTH`, `ANALYSIS_SEGS`, `LINE_TEXT`, `BIDI`, `KP_*`) | `64 KiB` per buffer | Excess capacity shrunk/dropped on return; `trim_measurement_scratch()` clears metric scratch |
| `gpui-keybinding` | `MAX_USER_OVERRIDES_JSON_BYTES` / `MAX_USER_OVERRIDES_COUNT` | `1 MiB` bytes, `4,096` entries | Rejects oversized JSON inputs up front and stops deserialization on entry 4,097 |
| `gpui-keybinding` | TLS discovery caches (`SEARCH_CACHE`, `HINTS_*_CACHE`) | `16` palette sets / `32` hint sets, `64` queries/prefixes each, `256` B max query | Deterministic FIFO eviction + unreferenced `Rc` pruning + O(1) content fingerprint in `HINTS_REV_CACHE`; `clear_discovery_caches()` |
| `gpui-keybinding` | `KeybindingRegistry` per-preset caches | `64` queries / `64` prefixes per preset, `256` B max query | FIFO eviction; cleared automatically on `register()`, `invalidate()`, or `revision()` change |

## Annex C: Versioned QA reports and `python-surface.toml` dispositions { #annex-c-reports-and-parity }

| Crate | Report / capability ID | Schema / version | `python-surface.toml` disposition | Python surface path |
| :--- | :--- | :---: | :--- | :--- |
| `gpui-layout-expr` | `gpui-layout-expr.generated-behavior` | — | `non-consumer` | `gpui_toolkit.layout` (Rust compile-time authoring tool) |
| `gpui-builder` | `gpui-builder-benchmark-coverage` (`benchmark_report()`) | `v1` (27 cases) | `declarative` / `command` | `gpui_toolkit.layout.Container`, `solve`, `solve_matrix` |
| `gpui-pretext` | `gpui-pretext-language-support` (`language_support_report()`) | `v1` (7 categories) | `direct` | `gpui_toolkit.text.TextReports` |
| `gpui-pretext` | `gpui-pretext-locale-golden-cases` (`locale_golden_report()`) | `v1` (7 cases) | `direct` | `gpui_toolkit.text.TextReports` |
| `gpui-pretext` | `gpui-pretext-benchmark-baselines` (`benchmark_baseline_report()`) | `v1` (5 cases, 4 comparators) | `direct` | `gpui_toolkit.text.TextReports` |
| `gpui-keybinding` | `gpui-keybinding.registry` | — | `direct` | `gpui_toolkit.keybindings.KeybindingRegistry` |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ast"></a>**AST** | Abstract Syntax Tree representing parsed XLE layout expressions (`Vec<LayoutNode>`). | [Layout expressions contract (`gpui-layout-expr`)](#layout-expr-contract) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework maintained in `sotf-3rdparties`. | [Multiline text measurement and line breaking contract (`gpui-pretext`)](#pretext-contract) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeted by pure-Rust crates without native windowing dependencies. | [Multiline text measurement and line breaking contract (`gpui-pretext`)](#pretext-contract) |
| <a id="glossary-xle"></a>**XLE** | Expression Layout Language, the compact one-line UI tree notation parsed by `gpui-layout-expr`. | [Layout expressions contract (`gpui-layout-expr`)](#layout-expr-contract) |
