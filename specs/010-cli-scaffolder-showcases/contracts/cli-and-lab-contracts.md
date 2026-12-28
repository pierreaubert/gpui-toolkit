# Public API, CLI, and lab contracts: Partition 010

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 1.2.0
* **Partition:** `010-cli-scaffolder-showcases`

## Unified CLI wire and library contract (`gpui-toolkit-cli`) { #cli-contract }

`crates/gpui-toolkit-cli` declares `#![forbid(unsafe_code)]` on both `src/lib.rs` and `src/main.rs`, sets `publish = false`, and consumes `gpui-component-lab` and `gpui-themes` with `default-features = false` (excluding `gpui-miniapp` and interactive binaries, though both crates still list `gpui` and `gpui-ui-kit` unconditionally, tracked in `GAP-009` in `spec.md`). The binary `src/main.rs` delegates every command to `run_command_with_format`, so spawning `gpui-toolkit --json` and calling the Rust library emit identical envelopes.

```rust
pub const API_VERSION: u32 = 1;
pub const ERROR_TYPE: &str = "error";
pub const CONFIG_FILE_NAME: &str = "toolkit.toml";
pub const MAX_CONFIG_FILE_BYTES: u64 = 1024 * 1024;
pub const CATALOG_BEGIN: &str = "<!-- BEGIN GENERATED: toolkit-catalog -->";
pub const CATALOG_END: &str = "<!-- END GENERATED: toolkit-catalog -->";
pub const TOOLKIT_ROOT_ENV: &str = "GPUI_TOOLKIT_ROOT";
pub const DEFAULT_SEARCH_LIMIT: usize = 20;
pub const DEFAULT_LAYOUT_FN: &str = "expanded_layout";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope<T: Serialize> {
    pub api_version: u32,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEnvelope {
    pub api_version: u32,
    #[serde(rename = "type")]
    pub kind: String, // always "error"
    pub error: String,
    pub code: ErrorCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Vec<Suggestion>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    Unknown,          // ERR_UNKNOWN
    InvalidArgument,  // ERR_INVALID_ARGUMENT
    WriteFailed,      // ERR_WRITE_FAILED
    CatalogLoad,      // ERR_CATALOG_LOAD
    UnknownComponent, // ERR_UNKNOWN_COMPONENT
    UnknownTemplate,  // ERR_UNKNOWN_TEMPLATE
    FileExists,       // ERR_FILE_EXISTS
    NoSource,         // ERR_NO_SOURCE
    UnknownTheme,     // ERR_UNKNOWN_THEME
    LayoutParse,      // ERR_LAYOUT_PARSE
    LayoutInvalid,    // ERR_LAYOUT_INVALID
    InvalidConfig,    // ERR_INVALID_CONFIG
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat { Text, Json, Both }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub text: String,
    pub json: String,
    pub exit_code: i32,
}

pub fn run_command(cli: &Cli) -> Result<CommandOutput, ToolkitError>;
pub fn run_command_with_format(cli: &Cli, format: OutputFormat) -> Result<CommandOutput, ToolkitError>;
pub fn build_manifest(command: &clap::Command) -> Manifest;
pub fn load_config(explicit: Option<&std::path::Path>) -> Result<LoadedConfig, ToolkitError>;
pub fn run_doctor(dir: &std::path::Path) -> DoctorReport;
pub fn upgrade_detect(dir: &std::path::Path, extra_rules: &[UpgradeRule]) -> Result<UpgradeDetect, ToolkitError>;
```

`ToolkitConfig` enforces `#[serde(deny_unknown_fields)]` across `[project]`, `[layout]` (`[[layout.components]]`), and `[upgrade]` (`[[upgrade.rules]]`). The complete subcommand, response discriminator, and error-code matrix appears in [Annex A](#annex-a-cli-matrix).

## Project scaffolder contract (`gpui-scaffolder`) { #scaffolder-contract }

`crates/gpui-scaffolder` declares `#![forbid(unsafe_code)]`, `publish = false`, and features `default = ["cli", "mobile"]`. It generates standalone projects from a single entry planner (`plan_scaffold_entries`) shared between non-mutating previews and atomic writes.

```rust
pub const DEFAULT_TEMPLATE: &str = "default";
pub const PYTHON_MOBILE_TEMPLATE: &str = "python-mobile";

#[derive(Debug, Clone)]
pub struct ScaffoldOptions {
    pub name: String,
    pub output_dir: std::path::PathBuf,
    pub force: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldFlags {
    pub template: String,
    pub no_ios: bool,
    pub no_android: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldedApp {
    pub app_dir: std::path::PathBuf,
    pub package_name: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldPreview {
    pub app: ScaffoldedApp,
    pub files: Vec<std::path::PathBuf>,
}

pub fn scaffold_app(options: &ScaffoldOptions) -> anyhow::Result<ScaffoldedApp>;
pub fn scaffold_app_with_flags(options: &ScaffoldOptions, flags: &ScaffoldFlags) -> anyhow::Result<ScaffoldedApp>;
pub fn preview_scaffold(options: &ScaffoldOptions) -> anyhow::Result<ScaffoldPreview>;
pub fn preview_scaffold_with_flags(options: &ScaffoldOptions, flags: &ScaffoldFlags) -> anyhow::Result<ScaffoldPreview>;
```

At `HEAD`, `gpui-scaffolder` pins `RUST_VERSION = "1.100"`, `GPUI_PACKAGE = "sotf-gpui-toolkit-gpui"`, `GPUI_VERSION = "0.2.3"`, `GPUI_GIT = "https://github.com/pierreaubert/sotf-3rdparties"`, `GPUI_REV = "e2bd32ed1594103ad31a77b79ae078ff0cf8f395"`, and `SCAFFOLD_TEMPLATE_VERSION = "4"`. Native `default` scaffolds emit `28` files (`8` desktop-only, `15` with `--no-android`, `21` with `--no-ios`) with Android Gradle `compileSdk = 36` / `targetSdk = 36` (matching `python-mobile`, whereas `gpui-showcase-android` remains on `35`) plus `[patch.crates-io]` entries for `block` and `12` workspace crates (`gpui-android`, `gpui-builder`, `gpui-d3rs`, `gpui-design`, `gpui-foreign-parent`, `gpui-ios`, `gpui-layout-expr`, `gpui-miniapp`, `gpui-pretext`, `gpui-profiler`, `gpui-ui-kit`, `gpui-ui-kit-macros`).

## Component lab and visual regression contract (`gpui-component-lab`) { #lab-contract }

`crates/gpui-component-lab` (`#![forbid(unsafe_code)]`, `publish = false`) exposes a headless data model and conformance library with `default-features = false` (currently linking `gpui` and `gpui-ui-kit` unconditionally, tracked in `GAP-009`), an interactive application behind `feature = "app"`, allocation-budget hooks behind `feature = "profiler"`, and macOS headless Metal rendering behind `feature = "visual-capture"`.

```rust
pub const MAX_STORY_JSON_BYTES: u64 = 4 * 1024 * 1024;
pub const COMPONENT_LAB_VISUAL_MANIFEST_SCHEMA_VERSION: u32 = 2;
pub const COMPONENT_LAB_VISUAL_DIFF_SCHEMA_VERSION: u32 = 2;
pub const COMPONENT_LAB_VISUAL_DIFF_REPORT_TYPE: &str = "gpui-component-lab-visual-diff";
pub const COMPONENT_LAB_REPRESENTATIVE_PR_LIMIT: usize = 232;
pub const COMPONENT_LAB_BASELINE_INDEX_SCHEMA_VERSION: u32 = 1;
pub const COMPONENT_LAB_GALLERY_SCHEMA_VERSION: u32 = 1;

pub fn shared_builtin_story_registry() -> &'static StoryRegistry;
pub fn shared_builtin_story_registry_arc() -> std::sync::Arc<StoryRegistry>;
pub fn builtin_story_registry() -> anyhow::Result<StoryRegistry>;
pub fn builtin_story_renderers() -> anyhow::Result<StoryRendererRegistry>;
pub fn load_story_documents(dir: &std::path::Path) -> anyhow::Result<Vec<StoryDocument>>;
pub fn reload_live_preview_state(
    stories_dir: &std::path::Path,
    tokens: &[std::path::PathBuf],
    last_seen: std::time::SystemTime,
) -> anyhow::Result<Option<LivePreviewReload>>;

pub fn validate_component_lab_conformance(
    registry: &StoryRegistry,
    documents: &[StoryDocument],
    token_report: &gpui_design_tools::DesignTokenValidationReport,
) -> ComponentLabConformanceReport;
pub fn ensure_component_lab_conformance_passed(report: &ComponentLabConformanceReport) -> anyhow::Result<()>;

pub fn promote_component_lab_baselines(
    renderer_id: &str,
    cases: &[ComponentLabVisualCase],
    index_path: &std::path::Path,
) -> anyhow::Result<ComponentLabBaselineIndex>;
pub fn generate_component_lab_gallery(
    renderer_id: &str,
    cases: &[ComponentLabVisualCase],
    gallery_root: &std::path::Path,
) -> anyhow::Result<ComponentLabGalleryReport>;

// Under feature = "app":
pub fn encode_lab_deep_link(story_id: &str, props: &[(&str, &str)]) -> String;
pub fn parse_lab_deep_link(query: &str) -> Option<LabDeepLink>;
pub fn coerce_prop_value(current: &StoryPropValue, raw: &str) -> StoryPropValue;

// Under feature = "visual-capture" (macOS MetalHeadlessRenderer at pixel_scale = 2):
pub fn capture_component_lab_cases(
    renderer_id: &str,
    cases: &[ComponentLabVisualCase],
    stories_dir: &std::path::Path,
    token_paths: &[std::path::PathBuf],
) -> anyhow::Result<ComponentLabCaptureReport>;
```

Default presets consist of `4` viewports (`mobile` `390x844`, `tablet` `834x1112`, `desktop` `1280x800`, `wide` `1728x1117`), `9` theme/design presets (`neutral`, `macos`, `apple-hig`, `material3`, `fluent`, `adwaita`, `breeze`, `carbon`, `reduced-motion`), and `2` motion presets (`system`, `reduced`). Schema versions and report identifiers appear in [Annex B](#annex-b-schemas).

## Multi-platform showcase and demo-site contract (`gpui-showcase`) { #showcase-contract }

`crates/gpui-showcase` (`#![forbid(unsafe_code)]` on `src/lib.rs` and native `src/main.rs`, `publish = false`) exposes `Showcase`, its group and section inventories, release-artifact reports, visual capture manifests, and optional macOS headless Metal capture (`feature = "visual-capture"`). On WebAssembly ([WASM](#glossary-wasm)), `#[wasm_bindgen(start)] pub fn start()` initializes `gpui_miniapp::web_init()` and boots `run_showcase()`.

```rust
pub const SHOWCASE_RELEASE_ARTIFACT_SCHEMA_VERSION: u32 = 1;
pub const SHOWCASE_RELEASE_ARTIFACT_REPORT_TYPE: &str = "gpui-showcase-release-artifacts";
pub const SHOWCASE_VISUAL_CAPTURE_SCHEMA_VERSION: u32 = 1;
pub const SHOWCASE_VISUAL_CAPTURE_REPORT_TYPE: &str = "gpui-showcase-visual-capture-manifest";

pub fn run_showcase();
pub fn showcase_release_artifact_report() -> ShowcaseReleaseArtifactReport;
pub fn showcase_visual_capture_manifest() -> ShowcaseVisualCaptureManifest;

impl Showcase {
    pub fn new(cx: &mut gpui::Context<Self>) -> Self;
    pub fn embedded_section(section: ShowcaseSection, cx: &mut gpui::Context<Self>) -> Self;
    pub fn select_section(&mut self, section: ShowcaseSection, cx: &mut gpui::Context<Self>);
}

// Under feature = "visual-capture" (macOS MetalHeadlessRenderer at pixel_scale = 2):
pub fn section_from_slug(section_slug: &str) -> Option<ShowcaseSection>;
pub fn theme_variant_from_id(id: &str) -> gpui_ui_kit::theme::ThemeVariant;
pub fn design_system_from_id(id: &str) -> gpui_design::DesignSystem;
pub fn capture_showcase_cases(
    renderer_id: &str,
    request: &ShowcaseCaptureRequest,
) -> anyhow::Result<ShowcaseCaptureReport>;
```

Mobile showcase host libraries (`gpui-showcase-ios`, `gpui-showcase-tvos`, `gpui-showcase-android`) export target-gated Foreign Function Interface ([FFI](#glossary-ffi)) entrypoints summarized in [Annex C](#annex-c-platforms).

---

## Annex A: CLI subcommands, response discriminators, and error codes { #annex-a-cli-matrix }

| Command path | JSON supported | Response `type` discriminators | Exit code `1` conditions |
| :--- | :---: | :--- | :--- |
| `manifest` | yes | `manifest`, `error` | Serialization error |
| `init` | yes | `init.run`, `error` | Invalid dir/filename, unterminated or reversed catalog block, I/O failure |
| `component` | yes | `component.list`, `component.detail`, `component.detail.props`, `component.batch`, `error` | `--props` without name, unknown component (single lookup), catalog load failure |
| `search` | yes | `search`, `error` | Catalog load failure |
| `template` | yes | `template.list`, `template.show`, `template.skeleton`, `template.copy`, `error` | `--out` without ID, unknown template, existing target file, I/O failure |
| `eject` | yes | `eject`, `error` | Non-PascalCase name, missing checkout or source, symlink in source tree, existing target file, I/O failure |
| `theme` | no (group) | none | Usage error (`2`) |
| `theme list` | yes | `theme.list`, `error` | Serialization error |
| `theme build` | yes | `theme.build`, `theme.build.check`, `error` | Unknown preset, invalid dir/filename, I/O failure, or `--check` finding stale or missing output |
| `theme targets` | yes | `theme.targets`, `error` | Unknown preset |
| `doctor` | yes | `doctor`, `error` | Any check with status `fail` (`config`, `catalog`, `story-coverage`) |
| `upgrade` | yes | `upgrade.list`, `upgrade.detect`, `error` | Invalid config/dir, or `--detect` finding count `> 0` |
| `gap-report` | yes | `gap-report`, `error` | Invalid area outside `GAP_AREAS`, blank title, invalid config |
| `layout` | no (group) | none | Usage error (`2`) |
| `layout check` | yes | `layout.check`, `error` | Parse error (`ERR_LAYOUT_PARSE`), validation error (`ERR_LAYOUT_INVALID`), invalid config |
| `layout expand` | yes | `layout.expand`, `error` | Parse/validation error, multi-root or repeated root, invalid Rust fn name, existing file |
| `layout grammar` | yes | `layout.grammar`, `error` | Serialization error |

Embedded `gpui-toolkit-cli` templates (`TEMPLATES`, `5` total): `settings-page` (`page`), `dashboard-page` (`page`), `form-section` (`block`), `empty-page` (`page`, `hidden: true`), and `theme-custom` (`theme`).

## Annex B: Component lab and showcase schema catalog { #annex-b-schemas }

| Report struct | Crate | `report_type` constant | `schema_version` | Coverage (`HEAD`) |
| :--- | :--- | :--- | :---: | :--- |
| `ComponentLabVisualManifest` | `gpui-component-lab` | none (struct field) | `2` | `232` stories (`COMPONENT_LAB_REPRESENTATIVE_PR_LIMIT = 232`) |
| `ComponentLabVisualDiffReport` | `gpui-component-lab` | `gpui-component-lab-visual-diff` | `2` | `10` `ComponentLabVisualDiffStatus` variants |
| `ComponentLabBaselineIndex` | `gpui-component-lab` | none (struct field) | `1` | Renderer-scoped `baseline/index.json` + `fnv1a64` checksums |
| `ComponentLabGalleryReport` | `gpui-component-lab` | none (struct field) | `1` | 4x3 PNG contact sheets (`320x200` tiles, `16px` gutter) |
| `ComponentLabCaptureReport` | `gpui-component-lab` | `gpui-component-lab-render-capture` | `1` | macOS `MetalHeadlessRenderer` at `pixel_scale = 2` |
| `ShowcaseReleaseArtifactReport` | `gpui-showcase` | `gpui-showcase-release-artifacts` | `1` | `7` artifacts (`5` `Ready`, `1` `ManualGate`, `1` `ExternalGate`) |
| `ShowcaseVisualCaptureManifest` | `gpui-showcase` | `gpui-showcase-visual-capture-manifest` | `1` | `76` sections x `2` viewports (`desktop`, `narrow`) = `152` captures |
| `ShowcaseCaptureReport` | `gpui-showcase` | `gpui-showcase-render-capture` | `1` | macOS `MetalHeadlessRenderer` with bundled `CosmicTextSystem` fonts |

## Annex C: Mobile host and browser demo target matrix { #annex-c-platforms }

| Host package / route | Artifact type | Entrypoint / build tool | Target configuration (`HEAD`) |
| :--- | :--- | :--- | :--- |
| `gpui-showcase-ios` | `staticlib`, `cdylib` (`libshowcase_ios.a`) | `#[unsafe(no_mangle)] pub extern "C" fn showcase_ios_start()` | XcodeGen `GPUIShowcase`, iOS `15.0`, Swift `5.10`, `arm64`, bundle `org.spinorama.gpui-showcase` |
| `gpui-showcase-tvos` | `staticlib` (`libshowcase_tvos.a`) | `#[unsafe(no_mangle)] pub extern "C" fn showcase_tvos_start()` | XcodeGen `GPUIShowcaseTV`, tvOS `15.0`, Swift `5.10`, nightly `-Zbuild-std`, bundle `org.spinorama.gpui-showcase.tv` |
| `gpui-showcase-android` | `cdylib` (`libshowcase_android.so`) | `#[unsafe(no_mangle)] pub fn android_main(app: AndroidApp)` | Gradle `compileSdk = 35`, `minSdk = 26`, `targetSdk = 35`, `arm64-v8a`, `org.spinorama.gpui.showcase` (while `gpui-scaffolder` generates `compileSdk = 36` / `targetSdk = 36`) |
| `gpui-showcase` (WASM) | Trunk web bundle (`data-wasm-opt="2"`) | `#[wasm_bindgen(start)] pub fn start()` | Port `8081`, `COOP: same-origin`, `COEP: require-corp`, `demo-shell.js`, `?section=`, `?theme=`, `?style=`, `?qa=1` |
| `docs/demos/catalog.json` | Hosted demo site (`target/demo-site/`) | `just demo-site` / `just docs-site` | `6` apps (`showcase`, `d3rs`, `mesh`, `spinorama`, `px`, `hello`), `11` featured captures, `/docs/` static guides |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the native C ABI or JNI boundary isolating mobile showcase host entrypoints. | [Multi-platform showcase and demo-site contract (`gpui-showcase`)](#showcase-contract) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU browsers via Trunk and `gpui_web`. | [Multi-platform showcase and demo-site contract (`gpui-showcase`)](#showcase-contract) |
