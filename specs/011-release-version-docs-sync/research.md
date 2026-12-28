# Phase 0 research: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `011-release-version-docs-sync`
* **Specification:** `specs/011-release-version-docs-sync/spec.md`

## Workspace version lockstep findings { #version-findings }

Root `Cargo.toml` sets `[workspace.package] version = "0.12.0"`, `pyproject.toml` sets `0.12.0`, `crates/gpui-python-runtime/pyproject.toml` sets `0.12.0`, and `crates/gpui-python-runtime/python/gpui_toolkit/__init__.py` sets `__version__ = "0.12.0"`. Running `python3 scripts/sync_versions.py --check` currently fails with `multiple version declarations disagree in Cargo.lock: ['0.12.0', '0.12.1', '0.12.2']`.

Out of 38 workspace members under `crates/`:

- **5 packages already inherit `version.workspace = true`:** `gpui-mesh`, `gpui-python-runtime`, `gpui-release-gates`, `gpui-toolkit`, and `gpui-toolkit-cli`.
- **2 packages hardcode `0.12.2`:** `gpui-design` and `gpui-ui-kit`.
- **6 packages hardcode `0.12.1`:** `gpui-au`, `gpui-audio-kit`, `gpui-d3rs`, `gpui-linux-foreign`, `gpui-scene3d`, and `gpui-themes`.
- **25 packages hardcode `0.12.0`:** `gpui-android`, `gpui-builder`, `gpui-component-lab`, `gpui-dataset-transformation`, `gpui-design-tools`, `gpui-foreign-parent`, `gpui-hello-web`, `gpui-ios`, `gpui-keybinding`, `gpui-layout-expr`, `gpui-macos-platform-view`, `gpui-miniapp`, `gpui-pretext`, `gpui-profiler`, `gpui-px`, `gpui-python-mobile-android`, `gpui-python-mobile-ios`, `gpui-scaffolder`, `gpui-showcase`, `gpui-showcase-android`, `gpui-showcase-ios`, `gpui-showcase-tvos`, `gpui-ui-kit-macros`, `gpui-web-foreign`, and `gpui-win-foreign`.

**Decision:** Migrate all 33 hardcoded manifests to `version.workspace = true` and refresh `Cargo.lock` via `cargo check --workspace` so `scripts/sync_versions.py --check` resolves every workspace package to `0.12.0`. Cargo resolves `version.workspace = true` inside `cargo package --locked` for wave-1 crates (`gpui-layout-expr` and `gpui-profiler`).

## Release-gates metadata findings { #release-gates-findings }

Inspection of `crates/gpui-release-gates/src/*.rs` identified `0.11.8` strings and `reviewed_on = "2026-12-10"` across five source modules:

- `publish_plan.rs`: lines 134, 135, 144, 154, 164, 254, 274.
- `release_packaging.rs`: lines 131, 132, 140, 141, 149, 158, 240, 260.
- `release_notes.rs`: lines 229, 230, 239, 240, 250, 461, 476, 496, 568.
- `release_qa.rs`: lines 334, 540, 555, 575, 596.
- `dependency_hygiene.rs`: lines 333, 360.

**Decision:** Refresh `reviewed_on` to `"2026-12-28"` and update `0.11.8` references to `0.12.0` after re-verifying `cargo package --locked -p gpui-layout-expr` and `cargo package --locked -p gpui-profiler`, while keeping `vendored_patches.rs` (`last_reviewed` dates within the 90-day `qa_docs_policy.py` window) unchanged and preserving blocking statuses on unexecuted external gates.

## Aggregate facade reconciliation findings { #facade-findings }

`CRATE_STABILITY_MANIFEST` in `crates/gpui-release-gates/src/stability.rs` lists 33 crates (`32` non-facade packages). `crates/gpui-toolkit/src/lib.rs` currently re-exports 19 crates, leaving 13 crates outside the facade:

- **2 top-level application crates (excluded):** `gpui-hello-web` and `gpui-showcase` (`InternalOnly`, `DoNotPublish`, binary/demo shells). Together with the 5 mobile host wrapper crates (`gpui-showcase-{ios,tvos,android}` and `gpui-python-mobile-{ios,android}`), these remain outside library re-exports and are documented in `crates/gpui-toolkit/src/lib.rs`.
- **11 omitted library crates (reconciled via features):**
  - `AggregateFeature::Ui`: `gpui-layout-expr` behind `layout-expr` (implied by `ui`).
  - `AggregateFeature::Charts`: `gpui-mesh`, `gpui-dataset-transformation`, and `gpui-scene3d` (`default-features = false`) behind `mesh`, `dataset-transformation`, `scene3d`, and `charts-3d` (implied by `charts`, leaving `charts-core` unchanged with only `gpui-d3rs` and `gpui-px`).
  - `AggregateFeature::Tooling`: `gpui-toolkit-cli` behind `toolkit-cli` (implied by `tooling`).
  - `AggregateFeature::Platform`: `gpui-foreign-parent` (`foreign-parent`) and `gpui-android` (`android`) unconditionally, plus OS-gated `gpui-macos-platform-view` (`macos-platform-view`, `target_os = "macos"`), `gpui-linux-foreign` (`linux-foreign`, `target_os = "linux"`), `gpui-win-foreign` (`win-foreign`, `target_os = "windows"`), and `gpui-web-foreign` (`web-foreign`, `target_family = "wasm"`), all wired into `platform`.

Root `Cargo.toml` `[workspace.dependencies]` currently omits `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-toolkit-cli`, `gpui-web-foreign`, and `gpui-win-foreign`. Adding them keeps `crates/gpui-toolkit/Cargo.toml` uniform (`{ workspace = true, optional = true }`). A host compile check confirmed all 8 host-compilable omitted crates build without errors on macOS.

## Style Dictionary JSON unification findings { #theme-schema-findings }

`crates/gpui-design-tools/src/lib.rs` (`inspect_token_value` and `flatten_style_dictionary`) requires Style Dictionary JSON documents with `root.presets[]`, where each preset has string `preset_id` and `tokens[]`, and each token has string `name`, `path` (`string[]`), `value`, and `token_type`. `gpui_themes::ThemeDesignToken` already declares those four exact Rust field names, whereas `EditorTheme::to_style_dictionary_json()` in `crates/gpui-themes/src/theme/token_export.rs` and `render_preset()` in `crates/gpui-toolkit-cli/src/theme.rs` emit `{"color": [{"name": ..., "path": [...], "value": ..., "type": "color"}]}`.

**Decision:** Update `EditorTheme::to_style_dictionary_json()` and `crates/gpui-toolkit-cli/src/theme.rs` to serialize `{"presets": [{"preset_id": "<id>", "tokens": [{"name": ..., "path": [...], "value": ..., "token_type": "color"}]}]}`, resolving `<id>` via `BuiltInThemePreset::from_id(&self.name).map(BuiltInThemePreset::id)` with `slugify_theme_name(&self.name)` fallback. Add `[dev-dependencies] gpui-design-tools = { workspace = true }` to `crates/gpui-themes/Cargo.toml` (acyclic, since `gpui-design-tools` depends only on `gpui-design`) to test `import_design_tokens`, `validate_design_tokens`, and `diff_design_tokens` directly on exported `EditorTheme` JSON.

## Documentation and link audit findings { #docs-findings }

Static scanning of `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, and crate README/AGENTS files found:

- `TUTORIAL.md`: obsolete manual `gpui = ...` override section (lines 111-125), `0.11.2` Python version references (lines 486, 500, 505, 646, 653), inaccurate statement in Agent workflow step 3 ("the Rust scaffolder does not generate Python projects"), missing `**Date:**` / `**Version:**` header metadata, and `DOC-2` / `DOC-11` prose violations.
- `docs/developer/rust.md`: obsolete manual `gpui = ...` replacement instruction (lines 72-83). Note that `scripts/build_docs_site.py` renders `docs/developer/rust.md` to `/docs/rust/index.html`, so `/showcase/`, `/px/`, `/d3rs/`, `/mesh/`, and `../python/` are intentional hosted-site routes and must be preserved.
- `README.md`: `0.11.x` reference (line 196), 3 broken links (`./MIGRATION.md`, `./qa.md`, `./docs/safety.md` when `./reviews/safety.md` exists), missing `**Date:**` / `**Version:**` header metadata, and `DOC-2` / `DOC-11` prose issues.
- `AGENTS.md`: 12 relative crate links missing the `crates/` prefix, `figma/DESIGN_SYSTEM_RULES.md` instead of `crates/figma/DESIGN_SYSTEM_RULES.md` (`figma/CODE_CONNECT_MAPPINGS.md` already resolves and must stay untouched), retired `gpui-px-showcase` binary name instead of `px-showcase`, and 3 broken references (`docs/superpowers/2026-10-07-api-conventions.md`, `docs/superpowers/2026-08-15-wasm-browser-target-design.md`, `../../GPUI.md`).
- `reviews/safety.md`: lists 6 directories (omitting `crates/gpui-linux-foreign/` and `crates/gpui-win-foreign/`) and obsolete file exception `crates/gpui-ui-kit/examples/qr_debug/misc.rs`, diverging from `scripts/qa_unsafe_policy.py` (8 directories, 9 files).
- Crate docs: `crates/gpui-design/README.md` (`version = "0.6"`), `crates/gpui-design/AGENTS.md` ("seven preset languages" instead of eight), `crates/gpui-design-tools/README.md` (`preset_count: 4, token_count: 128` instead of `8` and `520`), `crates/gpui-themes/AGENTS.md` (`version: 0.11.1`), `crates/gpui-d3rs/README.md` (`0.8` and line 164 upstream `zed.git` `gpui = "0.2.2"` reference), `crates/gpui-d3rs/AGENTS.md` (`version: 0.11.4`), `crates/gpui-px/README.md` (`0.8`, 11 families, `gpui-px-showcase`), `crates/gpui-px/AGENTS.md` (`version: 0.11.2`), `crates/gpui-ui-kit/README.md` (`version = "0.6.12"` and legacy `sotf` git URL), `crates/gpui-ui-kit/AGENTS.md` (`version: 0.11.3`), and `crates/gpui-ui-kit-macros/AGENTS.md` (`version: 0.11.1`).

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and pinned in `sotf-3rdparties`. | [Documentation and link audit findings](#docs-findings) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Release-gates metadata findings](#release-gates-findings) |
