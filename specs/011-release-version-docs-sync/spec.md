# Specification: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Status:** Draft
* **Partition / branch:** `011-release-version-docs-sync`
* **Owning crates:** `crates/gpui-toolkit`, `crates/gpui-release-gates`, `crates/gpui-themes`, `crates/gpui-design-tools`, `crates/gpui-toolkit-cli`, and workspace member manifests under `crates/`

## Scope and architectural role { #scope-and-role }

Feature `011` resolves the Track 1 governance, version-lockstep, aggregate facade, token-schema, and documentation drift items recorded across Partitions `001`, `002`, `005`, `006`, and `010` of the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace (`SPECS.md` v1.3.0). It operates across workspace manifests (`Cargo.toml` and `crates/**/Cargo.toml`), release-gate reports (`gpui-release-gates`), the `gpui-toolkit` aggregate facade, theme token exporters (`gpui-themes` and `gpui-toolkit-cli`), and user/agent documentation (`TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, `SPECS.md`, and crate READMEs).

Five concrete defects are in scope:

1. **Workspace version skew:** Out of 38 workspace members, 33 package manifests hardcode `version` strings (`0.12.0`, `0.12.1`, or `0.12.2`) rather than inheriting `version.workspace = true` (`0.12.0`), causing `scripts/sync_versions.py --check` to fail on `Cargo.lock` and leaving individual crates out of lockstep.
2. **Stale release-gate evidence:** `crates/gpui-release-gates/src/{publish_plan,release_packaging,release_notes,release_qa,dependency_hygiene}.rs` retain `0.11.8` evidence and `reviewed_on = "2026-12-10"` metadata despite `[workspace.package]` advancing to `0.12.0`.
3. **Aggregate facade omissions:** `gpui-release-gates::CRATE_STABILITY_MANIFEST` tracks 32 non-facade packages, whereas `crates/gpui-toolkit/src/lib.rs` re-exports only 19 crates, omitting 11 library crates (`gpui-mesh`, `gpui-dataset-transformation`, `gpui-scene3d`, `gpui-layout-expr`, `gpui-toolkit-cli`, `gpui-android`, `gpui-macos-platform-view`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-win-foreign`, `gpui-web-foreign`) and leaving `gpui-hello-web` and `gpui-showcase` without an explicit documented exclusion contract.
4. **Incompatible theme Style Dictionary JSON:** `EditorTheme::to_style_dictionary_json()` in `crates/gpui-themes/src/theme/token_export.rs` (mirrored in `crates/gpui-toolkit-cli/src/theme.rs`) emits `{"color": [..., "type": "color"]}`, which fails `gpui_design_tools::{inspect_token_value, flatten_style_dictionary}` (`{"presets": [{"preset_id": ..., "tokens": [..., "token_type": ...]}]}`).
5. **Stale onboarding and governance docs:** `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, and six crate README/AGENTS files retain `0.11.x` or `0.8` version references, outdated manual GPUI-dependency override instructions, or broken relative Markdown links.

Widget rendering, `thread_local!` state migration (`specs/012-*`), Python runtime host decoupling (`specs/013-*`), and C Application Binary Interface ([ABI](#glossary-abi)) or browser foreign-canvas renderer changes (`specs/014-*`) are explicitly out of scope.

## Developer and consumer scenarios { #scenarios }

### Scenario 1: Lockstep workspace versions and current 0.12.0 release-gate evidence (Priority: P1) { #scenario-1 }

A maintainer runs `python3 scripts/sync_versions.py --check` and `cargo test -p gpui-release-gates` before cutting a `0.12.0` Release Candidate ([RC](#glossary-rc)) or wave-1 `crates.io` dry-run to confirm every Cargo manifest, lockfile entry, Python package manifest, and executable release-gate report agrees on `0.12.0`.

- **Priority rationale:** Release packaging (`just release-rc 0.12.0`) and `CONST-04` refuse builds when crate manifests or release metadata diverge from `[workspace.package]`.
- **Independent test:** `python3 scripts/sync_versions.py --check`, `cargo test -p gpui-release-gates`, and `just qa-release-contract`.
- **Acceptance criteria:**
  1. **Given** all 38 workspace members under `crates/`, **When** `python3 scripts/sync_versions.py --check` executes after `Cargo.lock` refresh, **Then** every member `Cargo.toml` declares `version.workspace = true` and `sync_versions.py --check` exits `0` reporting `0.12.0`.
  2. **Given** `publish_plan()`, `release_packaging_report()`, `release_notes_report()`, `release_notes_artifact_report()`, `release_qa_matrix()`, `platform_capability_matrix()`, and `dependency_hygiene_report()`, **When** queried in tests or CLI reports, **Then** every report states `reviewed_on = "2026-12-28"`, cites `0.12.0` evidence without `0.11.8` strings, and preserves blocking states for unexecuted external gates and deferred registry waves.
  3. **Given** wave-1 packages `gpui-layout-expr` and `gpui-profiler`, **When** `cargo package --locked -p gpui-layout-expr` and `cargo package --locked -p gpui-profiler` execute, **Then** both emit valid `0.12.0` `.crate` archives from inherited workspace versions.

### Scenario 2: Reconciled gpui-toolkit facade across all 11 omitted library crates (Priority: P1) { #scenario-2 }

A Rust consumer imports 3D mesh crates (`gpui-mesh`, `gpui-dataset-transformation`, `gpui-scene3d`), layout expressions (`gpui-layout-expr`), CLI tooling (`gpui-toolkit-cli`), or foreign-parent/platform backends (`gpui-foreign-parent`, `gpui-android`, `gpui-macos-platform-view`, `gpui-linux-foreign`, `gpui-win-foreign`, `gpui-web-foreign`) through `gpui-toolkit` feature flags matching `gpui_release_gates::CRATE_STABILITY_MANIFEST`, while `charts-core` remains GPU-free and application crates remain explicitly excluded.

- **Priority rationale:** Resolves `001` `GAP-002` and `006` `GAP-005` so the aggregate crate matches the executable stability manifest without pulling heavy or platform-incompatible dependencies onto minimal consumers.
- **Independent test:** `cargo test -p gpui-toolkit --all-features` and `cargo check -p gpui-toolkit --no-default-features --features charts-core`.
- **Acceptance criteria:**
  1. **Given** `gpui-toolkit` with `--no-default-features --features <feature>`, **When** enabling `layout-expr`, `mesh`, `dataset-transformation`, `scene3d`, `charts-3d`, `toolkit-cli`, `foreign-parent`, `android`, `macos-platform-view`, `linux-foreign`, `win-foreign`, or `web-foreign`, **Then** each portable feature compiles on host targets and each target-specific backend (`au`, `macos-platform-view`, `linux-foreign`, `win-foreign`, `web-foreign`) compiles on its native target without failing `--all-features` on other OSes.
  2. **Given** `gpui-toolkit` with `--no-default-features --features charts-core`, **When** Cargo resolves the dependency graph, **Then** `gpui_d3rs` and `gpui_px` resolve without pulling `gpui-scene3d`, `gpui-mesh`, `gpui-dataset-transformation`, `ui`, or `release-gates`.
  3. **Given** `crates/gpui-toolkit/tests/feature_matrix.rs` with `release-gates` enabled, **When** verifying `crate_stability_manifest()` against facade coverage, **Then** every `CrateStability` entry is accounted for either as a re-exported feature or inside the documented excluded app set (`gpui-hello-web`, `gpui-showcase`, `gpui-toolkit`).

### Scenario 3: Unified EditorTheme Style Dictionary JSON schema (Priority: P1) { #scenario-3 }

A theme author or Continuous Integration ([CI](#glossary-ci)) pipeline exports theme tokens from `EditorTheme::to_style_dictionary_json()` or `gpui-toolkit theme build <preset>` and immediately validates, imports, or diffs the resulting file with `gpui-design-tools` (`gpui-import-design-tokens`, `gpui-validate-design-tokens`, and `gpui-diff-design-tokens`).

- **Priority rationale:** Resolves `002` `GAP-003` so theme color tokens and design-system geometry tokens share one Style Dictionary JSON wire contract.
- **Independent test:** `cargo test -p gpui-themes`, `cargo test -p gpui-design-tools`, and `cargo test -p gpui-toolkit-cli`.
- **Acceptance criteria:**
  1. **Given** any built-in or custom `EditorTheme`, **When** `to_style_dictionary_json()` or `gpui-toolkit theme build <preset>` serializes its tokens, **Then** the JSON root matches `{"presets": [{"preset_id": "<id>", "tokens": [{"name": "color.<key>", "path": ["color", "<key>"], "value": "#rrggbb[aa]", "token_type": "color"}, ...]}]}` and deserializes into `Vec<ThemeDesignToken>` for `tokens`.
  2. **Given** JSON output from `EditorTheme::to_style_dictionary_json()`, **When** passed to `gpui_design_tools::import_design_tokens`, `validate_design_tokens`, and `diff_design_tokens` under `DesignTokenFormat::StyleDictionaryJson`, **Then** import succeeds (`preset_count == 1`, `token_count == 20`), validation passes (`passed == true`), and diffs detect changed hex values without schema errors.

### Scenario 4: Accurate onboarding docs, safety policy, and link integrity (Priority: P2) { #scenario-4 }

A Rust developer, Python developer, or AI coding agent reads `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, and crate READMEs to scaffold a project, locate crate documentation, or audit unsafe boundaries without encountering broken links, retired `0.11.x` versions, or obsolete manual Cargo patches.

- **Priority rationale:** Resolves `010` `GAP-002`, `001` `GAP-003`, `002` `GAP-006`, and `005` `GAP-006` so onboarding and agent workflows reflect the actual `0.12.0` codebase.
- **Independent test:** `python3 scripts/qa_docs_policy.py`, `cargo test -p gpui-design-tools figma`, Markdown link check across updated docs, and `audit_doc.py` on `SPECS.md` and `specs/011-*`.
- **Acceptance criteria:**
  1. **Given** `TUTORIAL.md` and `docs/developer/rust.md`, **When** reading Rust scaffolding and Python installation steps, **Then** neither file instructs users to manually replace `gpui` in `gpui-scaffolder` output, Python package examples cite `0.12.0` instead of `0.11.2`, and the Agent workflow accurately references `gpui-scaffolder --template python-mobile`.
  2. **Given** `README.md`, `AGENTS.md`, `docs/developer/rust.md`, and `reviews/safety.md`, **When** verifying links and unsafe-boundary lists, **Then** all relative links in `README.md` and `AGENTS.md` resolve to existing files, `docs/developer/rust.md` preserves its hosted-site routes (`/showcase/`, `/px/`, `/d3rs/`, `/mesh/`, `../python/`) rendered to `/docs/rust/index.html` by `scripts/build_docs_site.py`, `README.md` cites `0.12.x`, `AGENTS.md` uses `crates/`-qualified paths and `px-showcase`, and `reviews/safety.md` matches the 8 directories and 9 files allowlisted in `scripts/qa_unsafe_policy.py`.

### Edge cases and failure modes { #edge-cases }

- **Platform-specific optional dependencies in `gpui-toolkit`:** Platform bindings (`gpui-au`, `gpui-macos-platform-view`, `gpui-linux-foreign`, `gpui-win-foreign`, `gpui-web-foreign`) depend on OS-specific crates (`gpui_macos`, `objc2-app-kit`, `gpui_linux`, `gpui_windows`, `web-sys`). Unconditional dependencies on those crates would break `cargo check -p gpui-toolkit --all-features` on non-matching hosts, so each must live under its matching `[target.'cfg(...)'.dependencies]` table and `#[cfg(all(feature = "...", ...))]` re-export gate.
- **Duplicate `gpui` version resolution in `Cargo.lock`:** Workspace `[patch.crates-io]` and `sotf-3rdparties` pins must remain untouched so refreshing `Cargo.lock` updates only first-party workspace member versions (`0.12.1`/`0.12.2` -> `0.12.0`) without bumping third-party crates.
- **Custom and non-ASCII `EditorTheme` names in `preset_id`:** When a user edits a theme with blank or punctuation-only `name`, `preset_id` derivation must still emit a non-empty valid string (`BuiltInThemePreset::id` for built-ins, falling back to `slugify_theme_name` yielding `"custom-theme"` when empty) so `gpui-design-tools` never sees an empty or null `preset_id`.
- **Single-source JSON generation in `gpui-toolkit-cli`:** `crates/gpui-toolkit-cli/src/theme.rs` previously duplicated `StyleDictionaryDocument` with `"color"` and `"type"` keys. Updating it alongside `EditorTheme::to_style_dictionary_json()` prevents `theme_build_matches_editor_theme_json_for_all_presets` drift.

## Functional requirements { #functional-requirements }

- **FR-001:** Every workspace member `Cargo.toml` listed under `[workspace.members]` in root `Cargo.toml` (all 38 packages) `MUST` declare `version.workspace = true` under `[package]`, and `Cargo.lock` `MUST` resolve all 38 workspace packages to `0.12.0` so `python3 scripts/sync_versions.py --check` exits `0`.
- **FR-002:** `crates/gpui-release-gates/src/{publish_plan,release_packaging,release_notes,release_qa,dependency_hygiene}.rs` `MUST` refresh `reviewed_on` to `"2026-12-28"` and update stale `0.11.8` evidence references to `0.12.0` while preserving honest `BlockedByPredecessor`, `Deferred`, `Partial`, `ManualRequired`, and `ExternalGate` statuses for unexecuted gates.
- **FR-003:** Root `Cargo.toml` `[workspace.dependencies]` `MUST` include entries for `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-toolkit-cli`, `gpui-web-foreign`, and `gpui-win-foreign` (`version = "0.12"`).
- **FR-004:** `crates/gpui-toolkit/Cargo.toml` and `crates/gpui-toolkit/src/lib.rs` `MUST` expose features and feature-gated re-exports for all 11 previously omitted library crates (`layout-expr`, `mesh`, `dataset-transformation`, `scene3d`, `charts-3d`, `toolkit-cli`, `foreign-parent`, `android`, `macos-platform-view`, `linux-foreign`, `win-foreign`, `web-foreign`), wired into `ui`, `charts`, `tooling`, and `platform` matching `gpui_release_gates::AggregateFeature`, while keeping `charts-core` restricted to `gpui-d3rs` and `gpui-px` (`default-features = false`).
- **FR-005:** `crates/gpui-toolkit/Cargo.toml` `MUST` place OS-specific dependencies (`gpui-au`, `gpui-macos-platform-view`, `gpui-linux-foreign`, `gpui-win-foreign`, `gpui-web-foreign`) under matching `[target.'cfg(...)'.dependencies]` tables and `crates/gpui-toolkit/src/lib.rs` `MUST` document why binary/app crates (`gpui-hello-web`, `gpui-showcase`) and mobile host wrappers remain excluded.
- **FR-006:** `crates/gpui-toolkit/tests/feature_matrix.rs` `MUST` verify feature compilation for all added library features and verify that every `CRATE_STABILITY_MANIFEST` entry is either re-exported by `gpui-toolkit` or listed in the explicit excluded-app set.
- **FR-007:** `EditorTheme::to_style_dictionary_json(&self)` in `crates/gpui-themes/src/theme/token_export.rs` `MUST` emit `{"presets": [{"preset_id": "<id>", "tokens": [{"name": "color.<key>", "path": ["color", "<key>"], "value": "#rrggbb[aa]", "token_type": "color"}, ...]}]}`, where `<id>` equals `BuiltInThemePreset::id()` for matching built-ins and `slugify_theme_name(&self.name)` otherwise, and `crates/gpui-toolkit-cli/src/theme.rs` (`theme_build` / `theme_check`) `MUST` emit identical bytes.
- **FR-008:** `crates/gpui-themes` tests `MUST` assert round-trip acceptance of `EditorTheme::to_style_dictionary_json()` through `gpui_design_tools::{import_design_tokens, validate_design_tokens, diff_design_tokens}` under `DesignTokenFormat::StyleDictionaryJson`.
- **FR-009:** `TUTORIAL.md` and `docs/developer/rust.md` `MUST` remove the obsolete manual `gpui = ...` Cargo edit step after `gpui-scaffolder`, update `0.11.2` references to `0.12.0`, and document `gpui-scaffolder --template python-mobile` accurately in the Agent workflow. `TUTORIAL.md` `MUST` also include `**Date:**` and `**Version:**` metadata in the top 15 lines and pass `audit_doc.py` with exit code `0`.
- **FR-010:** `README.md`, `AGENTS.md`, `reviews/safety.md`, and stale crate docs (`crates/gpui-design/{README,AGENTS}.md`, `crates/gpui-design-tools/README.md`, `crates/gpui-themes/AGENTS.md`, `crates/gpui-d3rs/{README,AGENTS}.md`, `crates/gpui-px/{README,AGENTS}.md`, `crates/gpui-ui-kit/{README,AGENTS}.md`, `crates/gpui-ui-kit-macros/AGENTS.md`) `MUST` resolve all relative links to existing repository paths, align versions with `0.12.0` / `0.12.x`, replace legacy `sotf` and upstream `zed.git` dependency snippets in `crates/gpui-ui-kit/README.md` and `crates/gpui-d3rs/README.md`, and synchronize `reviews/safety.md` with the 8 directory and 9 file entries in `scripts/qa_unsafe_policy.py`. `README.md` `MUST` also include `**Date:**` and `**Version:**` metadata in the top 15 lines and resolve `DOC-2` / `DOC-11` issues so `audit_doc.py` exits `0`. `docs/developer/rust.md` `MUST` preserve its hosted-site routes (`/showcase/`, `/px/`, `/d3rs/`, `/mesh/`, `../python/`) rendered to `/docs/rust/index.html` by `scripts/build_docs_site.py`.
- **FR-011:** `SPECS.md` and affected baseline specs (`001`, `002`, `005`, `006`, `010`) `MUST` record resolution of Track 1 gaps (`001 GAP-001..003`, `002 GAP-003/006`, `005 GAP-005/006`, `006 GAP-004/005`, `010 GAP-002/007`) and pass `audit_doc.py` with exit code `0`.

## Key entities and public contracts { #entities-and-contracts }

Detailed tables of crate versions, feature mappings, and JSON payloads appear in [Annex A](#annex-a-contracts) and `specs/011-release-version-docs-sync/data-model.md`.

- **`version.workspace = true` (`Cargo.toml` and `crates/**/Cargo.toml`):** Single-source version inheritance across all 38 workspace members verified by `scripts/sync_versions.py --check`.
- **`gpui-release-gates` reports:** Versioned `const` structs (`PublishPlan`, `ReleasePackagingReport`, `ReleaseNotesReport`, `ReleaseNotesArtifactReport`, `ReleaseQaMatrix`, `PlatformCapabilityMatrix`, `DependencyHygieneReport`) refreshed to `0.12.0` and `reviewed_on: "2026-12-28"`.
- **`gpui-toolkit` feature graph:** Expanded feature matrix covering all 30 library crates (`19` existing plus `11` reconciled crates) while keeping `charts-core` minimal and excluding `2` app crates (`gpui-hello-web`, `gpui-showcase`) plus `5` mobile host wrappers.
- **Unified Style Dictionary JSON envelope:** `{"presets": [{"preset_id": String, "tokens": Vec<ThemeDesignToken>}]}` (with 20 `ThemeDesignToken` entries) shared across `gpui-design`, `gpui-design-tools`, `gpui-themes`, and `gpui-toolkit-cli`.

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading:** All modified Rust crates (`gpui-toolkit`, `gpui-release-gates`, `gpui-themes`, `gpui-design-tools`, `gpui-toolkit-cli`) preserve `#![forbid(unsafe_code)]` (`CONST-05`) and introduce zero new `unsafe` code or `scripts/qa_unsafe_policy.py` exceptions.
- **Dependency and fork lockstep (`CONST-03`, `CONST-04`):** Zero new git or external dependencies are added, `sotf-3rdparties` remains pinned to `e2bd32ed1594103ad31a77b79ae078ff0cf8f395`, and wave-1 `cargo package --locked -p gpui-layout-expr` / `cargo package --locked -p gpui-profiler` remain clean.
- **Platform and WASM matrix:** Portable new facade crates (`gpui-layout-expr`, `gpui-mesh`, `gpui-dataset-transformation`, `gpui-scene3d` default, `gpui-foreign-parent`) stay `wasm32`-compatible, and target-gated platform crates avoid breaking host builds across macOS, Linux, and Windows.
- **CLI envelope stability (`CONST-09`):** `gpui-toolkit theme build` keeps its `{apiVersion: 1, type: "theme.build", data: ...}` CLI envelope intact while updating the written `.tokens.json` file body to the unified Style Dictionary schema.

## Success criteria { #success-criteria }

- **SC-001:** `python3 scripts/sync_versions.py --check` exits `0` reporting `versions synchronized at 0.12.0`, and `PYTHONPATH=scripts python3 -m unittest scripts.tests.test_sync_versions` passes.
- **SC-002:** `cargo test -p gpui-release-gates` and `just qa-release-contract` pass with zero `0.11.8` or `2026-12-10` metadata remaining.
- **SC-003:** `cargo test -p gpui-toolkit --all-features` and `cargo check -p gpui-toolkit --no-default-features --features charts-core` exit `0`, with all 32 `CRATE_STABILITY_MANIFEST` entries accounted for.
- **SC-004:** `cargo test -p gpui-themes`, `cargo test -p gpui-design-tools`, and `cargo test -p gpui-toolkit-cli` pass, proving `EditorTheme::to_style_dictionary_json()` and `gpui-toolkit theme build` round-trip through `gpui_design_tools::{import,validate,diff}_design_tokens`.
- **SC-005:** `python3 scripts/qa_docs_policy.py` and `python3 scripts/qa_unsafe_policy.py` exit `0`, all relative Markdown links in `TUTORIAL.md`, `README.md`, `AGENTS.md`, and `reviews/safety.md` resolve, and `audit_doc.py` exits `0` on `TUTORIAL.md`, `README.md`, `SPECS.md`, and all `specs/011-*` documents.

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- Workspace version stays `0.12.0` (`[workspace.package]`), Rust edition 2024, MSRV `1.100`.
- `gpui-hello-web`, `gpui-showcase`, `gpui-showcase-{ios,tvos,android}`, and `gpui-python-mobile-{ios,android}` are application or host-shell crates rather than reusable Rust libraries, so excluding them from `gpui-toolkit` re-exports is intentional.
- Updating `EditorTheme::to_style_dictionary_json()` to emit `{"presets": ...}` supersedes the earlier standalone `{"color": ..., "type": ...}` shape in `gpui-themes` and `gpui-toolkit-cli`.

### Known gaps and scope boundaries { #known-gaps }

- **Track 2 (`specs/012-*`):** Retained `thread_local!` caches, `AccessibilityTree` lifecycle hooks, `gpui-px::acoustics` SVG/accessibility, and `ColorScale::Custom(_)` shaders are deferred to Track 2.
- **Track 3 (`specs/013-*`):** Standalone Python host decoupling, `App.serve()`/`App.run()`, incremental IR patching, and `python-surface.toml` parity classification are deferred to Track 3.
- **Track 4 (`specs/014-*`):** `gpui-au`/`gpui-ios` C ABI `bool` fixes, lock-free `gpui_au_parameter_set`, `WindowId` partitioning in `gpui-macos-platform-view`, and contract §16 `gpui_web` foreign-canvas rendering are deferred to Track 4.

---

## Annex A: Normative file and contract mapping { #annex-a-contracts }

| Artifact / crate | Current state (`HEAD`) | Target state (Feature `011`) | Verification check |
| :--- | :--- | :--- | :--- |
| 33 hardcoded `crates/**/Cargo.toml` + `Cargo.lock` | Mixed `0.12.0` / `0.12.1` / `0.12.2` | `version.workspace = true` (`0.12.0`) | `python3 scripts/sync_versions.py --check` |
| `crates/gpui-release-gates/src/*.rs` | `0.11.8` / `2026-12-10` evidence | `0.12.0` / `2026-12-28` evidence | `cargo test -p gpui-release-gates` |
| `crates/gpui-toolkit/{Cargo.toml,src/lib.rs}` | Re-exports 19 of 30 library crates | Re-exports all 30 library crates with target/feature gates; documents excluded apps | `cargo test -p gpui-toolkit --all-features` |
| `crates/gpui-themes/src/theme/token_export.rs` & `crates/gpui-toolkit-cli/src/theme.rs` | `{"color": [..., "type": "color"]}` | `{"presets": [{"preset_id": ..., "tokens": [..., "token_type": ...]}]}` | `cargo test -p gpui-themes` + `cargo test -p gpui-toolkit-cli` |
| `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, crate docs | Stale `0.11.x`/`0.8` versions, manual GPUI override, broken links | Synchronized `0.12.0`/`0.12.x` docs, valid links, accurate safety allowlist | `python3 scripts/qa_docs_policy.py` + link check |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Version lockstep check | `python3 scripts/sync_versions.py --check && PYTHONPATH=scripts python3 -m unittest scripts.tests.test_sync_versions` | Exit code 0 (`versions synchronized at 0.12.0`) |
| Release gates and wave-1 packaging | `cargo test -p gpui-release-gates && cargo package --locked -p gpui-layout-expr && cargo package --locked -p gpui-profiler` | Exit code 0 |
| Aggregate facade matrix | `cargo test -p gpui-toolkit --all-features && cargo check -p gpui-toolkit --no-default-features --features charts-core` | Exit code 0 |
| Theme and design-tools interoperability | `cargo test -p gpui-themes && cargo test -p gpui-design-tools && cargo test -p gpui-toolkit-cli` | Exit code 0 |
| Governance, lint, and document audit | `just lint-host && python3 scripts/qa_docs_policy.py && python3 scripts/qa_unsafe_policy.py` | Exit code 0 |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling convention across language or plugin boundaries. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, the automated test, lint, and conformance runners. | [Scenario 3: Unified EditorTheme Style Dictionary JSON schema](#scenario-3) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and pinned in `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-rc"></a>**RC** | Release Candidate, the offline reproducible archive bundle built by `just release-rc`. | [Scenario 1: Lockstep workspace versions and current 0.12.0 release-gate evidence](#scenario-1) |
