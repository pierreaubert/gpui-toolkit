# Public API and handoff contracts: Partition 002

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Partition:** `002-design-and-theming`

## Platform-adaptive design system contract (`gpui-design`) { #design-contract }

`crates/gpui-design` (`0.12.2`, `publish = false`, `#![forbid(unsafe_code)]`) exposes pure serializable design-rule data types by default (`default = []`) and gates GPU-accelerated User Interface ([GPUI](#glossary-gpui)) context integration behind `feature = "gpui"`. All eight built-in presets are tabulated in [Annex A](#annex-a-preset-matrix).

```rust
pub const DESIGN_DOCUMENTATION_REPORT_SCHEMA_VERSION: u32 = 1;
pub const DESIGN_DOCUMENTATION_REPORT_TYPE: &str = "gpui-design-documentation";
pub const DESIGN_RELEASE_PRESENTATION_SCHEMA_VERSION: u32 = 1;
pub const DESIGN_RELEASE_PRESENTATION_REPORT_TYPE: &str = "gpui-design-release-presentation";

pub enum DesignLanguage {
    Macos, AppleHig, Material3, Fluent, Adwaita, Breeze, Carbon, Neutral,
}
impl DesignLanguage {
    pub fn all() -> &'static [Self];
    pub fn as_str(&self) -> &'static str;
    pub fn from_id(value: &str) -> Option<Self>;
    pub fn label(&self) -> &'static str;
}

pub enum DesignPlatform { Macos, Ios, Windows, Android, Linux, Other }
impl DesignPlatform {
    pub fn current() -> Self;
}

pub struct DesignSystem {
    pub language: DesignLanguage,
    pub corners: CornerRadii,
    pub spacing: SpacingRules,
    pub interaction: InteractionRules,
    pub control_heights: ControlHeights, // #[serde(default)]
    pub elevation: ElevationRules,
    pub animation: AnimationRules,
    pub typography: TypographyRules,
    pub layout: LayoutThresholds,
    pub audio_controls: AudioControlRules,
    pub toggle_variant: ToggleVariant,
    pub label_position: LabelPosition,
    pub group_separator: GroupSeparatorStyle,
}

impl DesignSystem {
    pub fn neutral() -> Self;
    pub fn macos() -> Self;
    pub fn apple_hig() -> Self;
    pub fn material3() -> Self;
    pub fn fluent() -> Self;
    pub fn adwaita() -> Self;
    pub fn breeze() -> Self;
    pub fn carbon() -> Self;
    pub fn for_language(language: DesignLanguage) -> Self;
    pub fn from_language_id(id: &str) -> Option<Self>;
    pub fn for_platform(platform: DesignPlatform) -> Self;
    pub fn platform_default() -> Self;
    pub fn shared_for_language(language: DesignLanguage) -> std::sync::Arc<Self>;
    pub fn shared_platform_default() -> std::sync::Arc<Self>;

    pub fn style_dictionary_tokens(&self) -> std::sync::Arc<[DesignToken]>; // 65 tokens
    #[deprecated(note = "use style_dictionary_tokens; exports are current Arc snapshots")]
    pub fn style_dictionary_tokens_ref(&self) -> std::sync::Arc<[DesignToken]>;
    pub fn to_css_variables(&self) -> String;
    pub fn to_tailwind_theme_json(&self) -> String;
    pub fn mirrored_for_rtl(&self) -> Self;
    pub fn conformance_report(&self, _reduced_motion_required: bool) -> DesignConformanceReport;
    pub fn motion_spec(&self, reduced_motion: bool) -> MotionSpec;
}

// Validating rule constructors and scaling helpers
impl CornerRadii {
    pub fn new(sm: f32, md: f32, lg: f32, xl: f32, style: CornerRadiusStyle) -> Self;
}
impl SpacingRules {
    pub fn new(
        grid_unit: f32, control_padding_x: f32, control_padding_y: f32,
        control_gap: f32, section_gap: f32, card_padding: f32,
    ) -> Self;
    pub fn density_scale(&self) -> f32;
    pub fn scaled_control_padding_x(&self) -> f32;
    pub fn scaled_control_padding_y(&self) -> f32;
    pub fn scaled_control_gap(&self) -> f32;
    pub fn scaled_section_gap(&self) -> f32;
    pub fn scaled_card_padding(&self) -> f32;
}
impl ControlHeights {
    pub fn new(xs: f32, sm: f32, md: f32, lg: f32, xl: f32) -> Self;
}
impl TypographyRules {
    pub fn new(
        font_family: impl Into<String>, dynamic_sizing: bool,
        base_size: f32, small_size: f32, large_size: f32,
    ) -> Self;
    pub fn fluid_clamp_css(&self) -> String;
    pub fn xs_size(&self) -> f32;
    pub fn sm_size(&self) -> f32;
    pub fn md_size(&self) -> f32;
    pub fn lg_size(&self) -> f32;
    pub fn xl_size(&self) -> f32;
    pub fn xxl_size(&self) -> f32;
}
impl DensityTier {
    pub fn as_str(&self) -> &'static str;
    pub fn from_id(value: &str) -> Option<Self>;
    pub fn scale(&self) -> f32; // Compact: 0.75, Medium: 1.0, Expanded: 1.2
}

// Export and conformance reports
impl DesignTokenExport {
    pub fn for_all_presets() -> Self; // 8 presets x 65 tokens = 520 tokens
}
impl DesignConformanceReport {
    pub fn passed(&self) -> bool;
    pub fn assert_passed(&self, context: &str);
}
impl DesignConformanceMatrix {
    pub fn all_presets() -> Self; // 16 cases (8 presets x standard/reduced motion)
    pub fn passed(&self) -> bool;
    pub fn assert_all_pass(&self);
    pub fn findings(&self) -> Vec<(&DesignConformanceCase, &ConformanceFinding)>;
    pub fn to_markdown_table(&self) -> String;
}
impl DesignDocumentationReport {
    pub fn for_all_presets() -> Self;
    pub fn passed(&self) -> bool;
}
impl DesignReleasePresentation {
    pub fn for_all_presets() -> Self; // 3 Generated + 8 CaptureRequired assets
    pub fn blocking_assets(&self) -> Vec<&DesignReleaseAsset>;
    pub fn generated_assets(&self) -> Vec<&DesignReleaseAsset>;
}

// Feature-gated GPUI integration (`feature = "gpui"`)
#[cfg(feature = "gpui")]
pub trait DesignExt {
    fn design(&self) -> std::sync::Arc<DesignSystem>;
}
#[cfg(feature = "gpui")]
pub struct DesignSystemState { pub system: std::sync::Arc<DesignSystem> }
#[cfg(feature = "gpui")]
impl DesignSystemState {
    pub fn new() -> Self;
    pub fn with_language(language: DesignLanguage) -> Self;
    pub fn with_system(system: DesignSystem) -> Self;
}
```

## Design token tooling and CLI contract (`gpui-design-tools`) { #design-tools-contract }

`crates/gpui-design-tools` (`0.12.0`, `publish = false`, `#![forbid(unsafe_code)]`) has zero GPUI dependencies and supports both Style Dictionary JSON and World Wide Web Consortium Design Tokens Community Group ([W3C DTCG](#glossary-dtcg)) JSON across library functions and four Command-Line Interface ([CLI](#glossary-cli)) binaries gated by `feature = "cli"` (enabled in `default`).

```rust
pub const MAX_DESIGN_JSON_BYTES: usize = 16 * 1024 * 1024;
pub const DESIGN_TOKEN_VALIDATION_REPORT_SCHEMA_VERSION: u32 = 1;
pub const DESIGN_TOKEN_VALIDATION_REPORT_TYPE: &str = "gpui-design-token-validation";
pub const DESIGN_TOOLING_HANDOFF_REPORT_SCHEMA_VERSION: u32 = 1;
pub const DESIGN_TOOLING_HANDOFF_REPORT_TYPE: &str = "gpui-design-tooling-handoff";

pub enum DesignTokenFormat { StyleDictionaryJson, W3cDtcgJson }
impl DesignTokenFormat {
    pub fn parse(value: &str) -> anyhow::Result<Self>;
    pub fn as_str(self) -> &'static str;
}

pub struct DesignTokenExportOptions { pub compact: bool }
impl DesignTokenExportOptions {
    pub fn pretty() -> Self;
    pub fn compact() -> Self;
}

pub fn export_design_tokens(format: DesignTokenFormat) -> anyhow::Result<String>;
pub fn export_design_tokens_with_options(
    format: DesignTokenFormat,
    options: DesignTokenExportOptions,
) -> anyhow::Result<String>;
pub fn export_design_tokens_to_path(path: &std::path::Path, format: DesignTokenFormat) -> anyhow::Result<()>;
pub fn export_design_tokens_to_path_with_options(
    path: &std::path::Path,
    format: DesignTokenFormat,
    options: DesignTokenExportOptions,
    durable: bool,
) -> anyhow::Result<()>;
pub fn write_text_atomically(path: &std::path::Path, contents: impl AsRef<[u8]>) -> anyhow::Result<()>;
pub fn write_text_atomically_with_durability(
    path: &std::path::Path,
    contents: impl AsRef<[u8]>,
    durable: bool,
) -> anyhow::Result<()>;

pub fn import_design_tokens(input: &str, format: DesignTokenFormat) -> anyhow::Result<ImportedDesignTokens>;
pub fn import_design_tokens_from_path(
    path: &std::path::Path,
    format: DesignTokenFormat,
) -> anyhow::Result<ImportedDesignTokens>;

pub fn validate_design_tokens(
    input: &str,
    format: DesignTokenFormat,
    render_markdown: bool,
) -> anyhow::Result<DesignTokenValidationReport>;
pub fn validate_design_tokens_from_path(
    path: &std::path::Path,
    format: DesignTokenFormat,
    render_markdown: bool,
) -> anyhow::Result<DesignTokenValidationReport>;
pub fn validate_current_design_tokens(render_markdown: bool) -> anyhow::Result<DesignTokenValidationReport>;
pub fn ensure_passed(report: &DesignTokenValidationReport) -> anyhow::Result<()>;

pub fn diff_design_tokens(old: &str, new: &str, format: DesignTokenFormat) -> anyhow::Result<DesignTokenDiff>;
pub fn diff_design_tokens_from_paths(
    old: &std::path::Path,
    new: &std::path::Path,
    format: DesignTokenFormat,
) -> anyhow::Result<DesignTokenDiff>;
impl DesignTokenDiff {
    pub fn is_empty(&self) -> bool;
    pub fn is_breaking(&self) -> bool; // true when !removed.is_empty() || !changed.is_empty()
    pub fn to_markdown(&self) -> String;
}

pub const DESIGN_TOOLING_HANDOFF_ITEMS: &[DesignToolingHandoffItem]; // 6 rows
pub fn design_tooling_handoff_report() -> DesignToolingHandoffReport;
```

CLI binary surface (all under `required-features = ["cli"]`):

| Binary | Required and optional flags | Exit behavior |
| :--- | :--- | :--- |
| `gpui-export-design-tokens` | `-f/--format <fmt>` (default `style-dictionary-json`), `-o/--output <path>` (default `design-tokens/gpui-tokens.json`), `--compact`, `--durable` | Writes atomically and exits `0` on success |
| `gpui-import-design-tokens` | `-f/--format <fmt>`, `-i/--input <path>` | Exits non-zero if JSON parsing or token-shape validation fails |
| `gpui-validate-design-tokens` | `-f/--format <fmt>`, `-i/--input <path>` (optional), `--json`, `--report-json <path>`, `--report-markdown <path>`, `--durable` | Sets `conformance_markdown` to `""` when only `--json` is requested; writes requested report files before returning `ensure_passed(&report)` (non-zero on findings) |
| `gpui-diff-design-tokens` | `<old> <new>`, `-f/--format <fmt>`, `--json` | Exits `0` for empty or purely additive diffs (omitting trailing prose when `--json` is set); exits non-zero when `is_breaking()` is `true` or input has duplicate keys/missing required fields |

## Theme model, contrast solver, and editor contract (`gpui-themes`) { #themes-contract }

`crates/gpui-themes` (`0.12.1`, `publish = false`, `#![forbid(unsafe_code)]`) re-exports `gpui_ui_kit::{Color, ColorPickerMode, ColorPickerView}` alongside serializable theme models, Web Content Accessibility Guidelines ([WCAG](#glossary-wcag)) AA contrast repair, community bundle serialization, Cascading Style Sheets ([CSS](#glossary-css)) and token exports, and GPUI interactive views. Ten of the 12 built-in presets pass `validate_accessibility()`, while `MacosDark` and `MacosLight` preserve AppKit's `#ffffff` on `#007aff` accent (`4.02:1` contrast) as an intentional native exception.

```rust
pub const COMMUNITY_THEME_SCHEMA_VERSION: u32 = 1;
pub const MAX_THEME_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const WCAG_AA_MIN_RATIO: f32 = 4.5;

pub enum BuiltInThemePreset {
    Dark, Light, HighContrast, Nord, Dracula,
    Protanopia, Deuteranopia, Tritanopia,
    MacosDark, MacosLight, FluentDark, FluentLight,
}
impl BuiltInThemePreset {
    pub fn all() -> &'static [Self];
    pub fn id(self) -> &'static str;
    pub fn name(self) -> &'static str;
    pub fn from_id(id: &str) -> Option<Self>;
    pub fn accessibility(self) -> AccessibilityPalette;
    pub fn appearance(self) -> ThemeAppearance;
    pub fn to_theme(self) -> EditorTheme;
}

pub enum AccessibilityPalette { Standard, HighContrast, Protanopia, Deuteranopia, Tritanopia }
pub enum ThemeAppearance { Light, Dark }
impl ThemeAppearance {
    pub fn from_system_dark_flag(is_dark: bool) -> Self;
}

pub struct TimeOfDay { pub hour: u8, pub minute: u8 } // rejects >= 24 / >= 60 and unknown fields on serde
pub struct ThemeSchedule { pub light_start: TimeOfDay, pub dark_start: TimeOfDay }
pub enum ThemeModePreference { FollowSystem, Light, Dark, Scheduled { schedule: ThemeSchedule } }
impl ThemeModePreference {
    pub fn resolve(&self, system_appearance: ThemeAppearance, minutes_after_midnight: u16) -> ThemeAppearance;
    pub fn resolve_live(&self, system_dark: bool, minutes_after_midnight: u16) -> ThemeAppearance;
    pub fn follows_system(&self) -> bool;
}

pub struct ThemeTransition { pub duration_ms: u16, pub easing: ThemeTransitionEasing, pub cross_fade: bool }
impl ThemeTransition {
    pub fn disabled() -> Self;
    pub fn effective_duration_ms(self, reduce_motion: bool) -> u16;
    pub fn is_animated(self, reduce_motion: bool) -> bool;
    pub fn preview_progress(self, elapsed_ms: u16, reduce_motion: bool) -> f32;
}

pub struct AccentPalette { /* source, seed, accent, accent_hover, accent_muted, text_on_accent */ }
impl AccentPalette {
    pub fn from_seed(seed: Color, source: AccentSource, appearance: ThemeAppearance) -> Self;
}

pub struct ContrastIssue { pub pair: &'static str, pub ratio: f32, pub suggested: Color }
pub fn nearest_passing_color(foreground: Color, background: Color) -> Option<Color>;
pub fn token_aliases() -> &'static [(&'static str, &'static str)]; // 15 MUI-style aliases

#[serde(deny_unknown_fields)]
pub struct EditorTheme { /* base, text, border, accent, semantic, meter, button, playback, toast, plugin/graph/band/eq/spectrum/meter groups, separator_size, font_family, design_language */ }
impl EditorTheme {
    pub fn preset(preset: BuiltInThemePreset) -> Self;
    pub fn accessibility_preset(accessibility: AccessibilityPalette) -> Self;
    pub fn dark() -> Self;
    pub fn light() -> Self;
    pub fn high_contrast() -> Self;
    pub fn protanopia() -> Self;
    pub fn deuteranopia() -> Self;
    pub fn tritanopia() -> Self;
    pub fn nord() -> Self;
    pub fn dracula() -> Self;
    pub fn macos_dark() -> Self;
    pub fn macos_light() -> Self;
    pub fn fluent_dark() -> Self;
    pub fn fluent_light() -> Self;

    pub fn appearance(&self) -> ThemeAppearance;
    pub fn with_accent_palette(self, palette: AccentPalette) -> Self;
    pub fn with_accent_seed(self, seed: Color, source: AccentSource) -> Self;
    pub fn validate(&self) -> Result<(), String>;
    pub fn validate_accessibility(&self) -> Result<(), String>;
    pub fn accessibility_issues(&self) -> Vec<ContrastIssue>;
    pub fn suggested_contrast_fix(&self, pair: &str) -> Option<Color>;
    pub fn auto_fix_contrast(self) -> Self;
    pub fn accessibility_issue_count(&self) -> usize;
    pub fn accessibility_badge_static(&self) -> &'static str;
    pub fn accessibility_badge(&self) -> String;

    pub fn to_json(&self) -> Result<String, serde_json::Error>;
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error>; // enforces MAX_THEME_JSON_BYTES and validate()
    pub fn to_community_bundle(&self) -> CommunityThemeBundle;
    pub fn to_community_json(&self) -> Result<String, serde_json::Error>;
    pub fn to_rust_code(&self) -> String;

    pub fn named_color(&self, key: &str) -> Option<Color>; // 20 core tokens
    pub fn resolve_token_alias(&self, alias: &str) -> Option<Color>;
    pub fn style_dictionary_tokens(&self) -> Vec<ThemeDesignToken>;
    pub fn to_style_dictionary_json(&self) -> Result<String, serde_json::Error>;
    pub fn to_css_variables(&self) -> String;

    pub fn to_button_theme(&self) -> gpui_ui_kit::ButtonTheme;
    pub fn to_icon_button_theme(&self) -> gpui_ui_kit::IconButtonTheme;
    pub fn to_slider_theme(&self) -> gpui_ui_kit::SliderTheme;
    pub fn to_accordion_theme(&self) -> gpui_ui_kit::AccordionTheme;
    pub fn to_tabs_theme(&self) -> gpui_ui_kit::TabsTheme;
}

#[serde(deny_unknown_fields)]
pub struct CommunityThemeManifest { /* schema_version (default 1), id, display_name, author, license, tags, accessibility, preferred_mode, accent_source, transition */ }
#[serde(deny_unknown_fields)]
pub struct CommunityThemeBundle { pub manifest: CommunityThemeManifest, pub theme: EditorTheme }
impl CommunityThemeBundle {
    pub fn new(manifest: CommunityThemeManifest, theme: EditorTheme) -> Self;
    pub fn from_theme(theme: EditorTheme) -> Self;
    pub fn to_json(&self) -> Result<String, serde_json::Error>;
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error>; // enforces MAX_THEME_JSON_BYTES and validate()
    pub fn validate(&self) -> Result<(), String>;
}

pub struct ThemeGallery { pub entries: Vec<ThemeGalleryEntry> }
impl ThemeGallery {
    pub fn from_built_ins() -> Self;
    pub fn with_community_bundle(self, bundle: &CommunityThemeBundle) -> Self;
}

pub enum TuiThemePreset { SolarizedDark, SolarizedLight, Dracula, GruvboxDark, TokyoNight }
impl TuiAnsiPalette {
    pub fn to_editor_theme(&self) -> EditorTheme;
}

pub enum EditorTab { Colors, Preview, Export }
pub enum ExportFormat { Json, Rust, Css, Tokens }
pub struct ThemeEditor { /* 80 ColorField entries across 13 ColorGroup tabs */ }
impl ThemeEditor {
    pub fn new(cx: &mut gpui::Context<Self>) -> Self;
    pub fn accessibility_badge(&self) -> gpui::SharedString;
}
pub struct ComponentShowcase { /* renders Button, Typography, Badge, Alert, Card, etc. */ }
impl ComponentShowcase {
    pub fn new(theme: std::sync::Arc<EditorTheme>) -> Self;
    pub fn set_theme(&mut self, theme: std::sync::Arc<EditorTheme>);
}
```

## Figma static handoff contract (`figma/` and `crates/figma/`) { #figma-contract }

Static design handoff spans four repository artifacts verified in part by `gpui-design-tools` unit tests. Schema summaries and package features appear in [Annex B](#annex-b-schemas) and [Annex C](#annex-c-features).

- `figma/CODE_CONNECT_MAPPINGS.md`: Schema version `1` (`gpui-toolkit-figma-code-connect-mappings`, reviewed `2026-07-08`) mapping 9 Figma component sets to GPUI crates/APIs, `DesignTokenExport`, and visual-regression manifests, explicitly keeping live preview and external Figma publication as separate gates.
- `crates/figma/CODE_CONNECT_MAPPINGS.md`: Figma file `c7bS9PCykhmP2pjpaT0zKu` mapping 39 component nodes (`22` `gpui-ui-kit`, `10` `gpui-px`, `7` `gpui-audio-kit`) to workspace source paths, 23 `gpui-component-lab` story IDs, and builder snippet templates.
- `crates/figma/DESIGN_SYSTEM_RULES.md`: Translation rules from Figma Auto Layout, sizing, radii, and tokens into GPUI fluent builders (`VStack`/`HStack`, `DesignExt`, responsive chart sizing, no standalone `gpui-icons` crate).
- `crates/figma/component-library.html`: Static HTML/CSS reference sheet (`1,332` lines) referencing Figma's `html-to-design/capture.js` importer.

---

## Annex A: Built-in `DesignSystem` preset matrix { #annex-a-preset-matrix }

| Preset ID | Language | Platform default | Grid (`px`) | Min target (`px`) | `ControlHeights` (`xs/sm/md/lg/xl`) | Corner radii (`sm/md/lg/xl`, style) | Base font (`px`, family) | Motion (`fast/std/slow ms`, spring) |
| :--- | :--- | :--- | :---: | :---: | :---: | :--- | :--- | :--- |
| `neutral` | `Neutral` | `Other` (incl. WASM) | `4.0` | `32.0` | `24/28/34/40/48` | `4/8/12/16` (`Circular`) | `14.0`, `system-ui` | `100/200/400`, `false` |
| `macos` | `Macos` | `Macos` | `4.0` | `28.0` | `24/26/32/38/44` | `6/8/12/18` (`Continuous`) | `13.0`, `.SystemUIFont` | `100/200/350`, `true` |
| `apple_hig` | `AppleHig` | `Ios` | `4.0` | `44.0` | `28/34/44/50/56` | `10/16/22/30` (`Continuous`) | `15.0`, `.SystemUIFont` (dynamic) | `120/280/460`, `true` |
| `material3` | `Material3` | `Android` | `4.0` | `48.0` | `28/36/44/48/56` | `8/12/16/28` (`Circular`) | `14.0`, `Roboto` | `150/300/500`, `false` |
| `fluent` | `Fluent` | `Windows` | `4.0` | `32.0` | `24/28/32/40/48` | `4/4/8/8` (`Circular`) | `14.0`, `Segoe UI Variable` | `83/167/333`, `false` |
| `adwaita` | `Adwaita` | `Linux` | `6.0` | `40.0` | `24/30/36/42/48` | `8/12/16/18` (`Circular`) | `14.0`, `Adwaita Sans` | `100/200/300`, `false` |
| `breeze` | `Breeze` | opt-in | `4.0` | `32.0` | `24/28/34/40/48` | `4/6/8/10` (`Circular`) | `14.0`, `Noto Sans` | `75/150/250`, `false` |
| `carbon` | `Carbon` | opt-in | `2.0` | `32.0` | `24/32/40/48/56` | `0/0/0/0` (`Circular`) | `14.0`, `IBM Plex Sans` | `90/180/280`, `false` |

## Annex B: Report and wire schema catalog { #annex-b-schemas }

| Artifact / report type | Discriminator (`report_type`) | `schema_version` | Owner crate / path | Compatibility rule |
| :--- | :--- | :---: | :--- | :--- |
| `DesignDocumentationReport` | `gpui-design-documentation` | `1` | `crates/gpui-design` | Serializes 8 preset summaries, 16-case conformance matrix, and rendered Markdown. |
| `DesignReleasePresentation` | `gpui-design-release-presentation` | `1` | `crates/gpui-design` | Lists 3 `Generated` report assets and 8 `CaptureRequired` preset screenshots. |
| `DesignTokenValidationReport` | `gpui-design-token-validation` | `1` | `crates/gpui-design-tools` | Stable JSON keys (`schema_version`, `report_type`, `passed`, `findings`, `preset_count`, `token_count`, `conformance_markdown`). |
| `DesignToolingHandoffReport` | `gpui-design-tooling-handoff` | `1` | `crates/gpui-design-tools` | 6 handoff rows (`4` `implemented`, `1` `documented`, `1` `external-gate`). |
| `CommunityThemeBundle` | `manifest.schema_version` | `1` | `crates/gpui-themes` | Enforces `MAX_THEME_JSON_BYTES` (`4 MiB`), defaults missing `schema_version` to `1`, rejects any version `!= 1`, and denies unknown fields across bundle, manifest, `EditorTheme`, nested color structs, and `TimeOfDay`. |
| Static Figma Code Connect table | `gpui-toolkit-figma-code-connect-mappings` | `1` | `figma/CODE_CONNECT_MAPPINGS.md` | 9 component-set rows verified by `gpui-design-tools` unit tests. |

## Annex C: Cargo feature and binary matrix { #annex-c-features }

| Crate | Version | `publish` | Functional features | Pass-through workspace shim features | Binaries |
| :--- | :---: | :---: | :--- | :--- | :--- |
| `gpui-design` | `0.12.2` | `false` | `default = []`, `gpui = ["dep:gpui"]` | `autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `showcase`, `spinorama`, `tokio`, `urlencoding` | none |
| `gpui-design-tools` | `0.12.0` | `false` | `default = ["cli"]`, `cli = ["dep:clap"]` | `autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `showcase`, `spinorama`, `tokio`, `urlencoding` | `gpui-export-design-tokens`, `gpui-import-design-tokens`, `gpui-validate-design-tokens`, `gpui-diff-design-tokens` |
| `gpui-themes` | `0.12.1` | `false` | `default = ["app"]`, `app = ["dep:gpui-miniapp"]` | `autoeq`, `gpu-2d`, `gpu-3d`, `reqwest`, `showcase`, `spinorama`, `tokio`, `urlencoding` | `theme-editor`, `theme-showcase` |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-cli"></a>**CLI** | Command-Line Interface, implemented by the four Clap binaries in `gpui-design-tools`. | [Design token tooling and CLI contract (`gpui-design-tools`)](#design-tools-contract) |
| <a id="glossary-css"></a>**CSS** | Cascading Style Sheets custom property output generated by `DesignSystem` and `EditorTheme`. | [Theme model, contrast solver, and editor contract (`gpui-themes`)](#themes-contract) |
| <a id="glossary-dtcg"></a>**W3C DTCG** | World Wide Web Consortium Design Tokens Community Group JSON token format using `$value` and `$type` leaf keys. | [Design token tooling and CLI contract (`gpui-design-tools`)](#design-tools-contract) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored from Zed `v1.25.2` in `sotf-3rdparties`. | [Platform-adaptive design system contract (`gpui-design`)](#design-contract) |
| <a id="glossary-wcag"></a>**WCAG** | Web Content Accessibility Guidelines (`4.5:1` AA normal-text contrast floor enforced by `gpui-themes`). | [Theme model, contrast solver, and editor contract (`gpui-themes`)](#themes-contract) |
