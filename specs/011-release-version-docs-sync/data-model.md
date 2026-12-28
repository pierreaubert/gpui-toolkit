# Phase 1 data model: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `011-release-version-docs-sync`
* **Specification:** `specs/011-release-version-docs-sync/spec.md`

## Workspace version inheritance model { #version-model }

Every member listed in root `Cargo.toml` `[workspace.members]` (`38` packages) inherits `version.workspace = true` from `[workspace.package] version = "0.12.0"`. Python distribution metadata (`pyproject.toml`, `crates/gpui-python-runtime/pyproject.toml`, `crates/gpui-python-runtime/python/gpui_toolkit/__init__.py`) and `Cargo.lock` entries stay locked to `0.12.0` under `scripts/sync_versions.py --check`.

## Aggregate facade feature-to-crate mapping { #facade-model }

| Feature flag | Implied features | Re-exported crate(s) | Target gate | Stability manifest group |
| :--- | :--- | :--- | :--- | :--- |
| `layout-expr` | `dep:gpui-layout-expr` | `gpui_layout_expr` | all | `AggregateFeature::Ui` |
| `mesh` | `dep:gpui-mesh` | `gpui_mesh` | all | `AggregateFeature::Charts` |
| `dataset-transformation` | `mesh`, `dep:gpui-dataset-transformation` | `gpui_dataset_transformation` | all | `AggregateFeature::Charts` |
| `scene3d` | `mesh`, `dep:gpui-scene3d` | `gpui_scene3d` | all (`default-features = false`) | `AggregateFeature::Charts` |
| `charts-3d` | `mesh`, `dataset-transformation`, `scene3d` | 3D mesh and scene crates | all | `AggregateFeature::Charts` |
| `charts` | `ui`, `charts-core`, `charts-3d`, `gpui-d3rs/default`, `gpui-px/default` | Full 2D/3D charting and D3 primitives | all | `AggregateFeature::Charts` |
| `toolkit-cli` | `dep:gpui-toolkit-cli` | `gpui_toolkit_cli` | all | `AggregateFeature::Tooling` |
| `tooling` | `profiler`, `miniapp`, `design-tools`, `scaffolder`, `component-lab`, `python-runtime`, `toolkit-cli` | Support and CLI tooling crates | all | `AggregateFeature::Tooling` |
| `foreign-parent` | `dep:gpui-foreign-parent` | `gpui_foreign_parent` | all | `AggregateFeature::Platform` |
| `android` | `dep:gpui-android` | `gpui_android` | all | `AggregateFeature::Platform` |
| `macos-platform-view` | `dep:gpui-macos-platform-view` | `gpui_macos_platform_view` | `target_os = "macos"` | `AggregateFeature::Platform` |
| `linux-foreign` | `dep:gpui-linux-foreign` | `gpui_linux_foreign` | `target_os = "linux"` | `AggregateFeature::Platform` |
| `win-foreign` | `dep:gpui-win-foreign` | `gpui_win_foreign` | `target_os = "windows"` | `AggregateFeature::Platform` |
| `web-foreign` | `dep:gpui-web-foreign` | `gpui_web_foreign` | `target_family = "wasm"` | `AggregateFeature::Platform` |
| `platform` | `au`, `ios`, `android`, `foreign-parent`, `macos-platform-view`, `linux-foreign`, `win-foreign`, `web-foreign` | Platform and foreign-parent bindings | per-crate `cfg` | `AggregateFeature::Platform` / `Ios` |

Application binaries (`gpui-hello-web`, `gpui-showcase`) and mobile host wrappers (`gpui-showcase-{ios,tvos,android}`, `gpui-python-mobile-{ios,android}`) remain excluded from `gpui-toolkit` re-exports and are asserted explicitly in `crates/gpui-toolkit/tests/feature_matrix.rs`.

## Unified Style Dictionary JSON wire schema { #token-schema }

Both `EditorTheme::to_style_dictionary_json()` (`crates/gpui-themes/src/theme/token_export.rs`) and `render_preset()` (`crates/gpui-toolkit-cli/src/theme.rs`) emit a single Style Dictionary JSON document shape compatible with `gpui_design_tools::{inspect_token_value, flatten_style_dictionary}`:

```json
{
  "presets": [
    {
      "preset_id": "dark",
      "tokens": [
        {
          "name": "color.accent",
          "path": ["color", "accent"],
          "value": "#007acc",
          "token_type": "color"
        }
      ]
    }
  ]
}
```

Field invariants:

- **`presets`:** Non-empty array of length `1` for single-theme exports.
- **`preset_id`:** Resolved via `BuiltInThemePreset::from_id(&theme.name).map(BuiltInThemePreset::id)` when matching a built-in preset, otherwise `slugify_theme_name(&theme.name)` (guaranteed non-empty, defaulting to `"custom-theme"`).
- **`tokens`:** Exactly `20` sorted entries matching `EditorTheme::style_dictionary_tokens()`, deserializable directly as `Vec<ThemeDesignToken>` with `"token_type": "color"` and `#rrggbb` or `#rrggbbaa` hex `"value"`.

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-cli"></a>**CLI** | Command-Line Interface, referring here to `gpui-toolkit-cli` and `gpui-design-tools` binaries. | [Unified Style Dictionary JSON wire schema](#token-schema) |
