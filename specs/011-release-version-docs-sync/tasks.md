---
description: "Task breakdown for specs/011-release-version-docs-sync (Track 1)"
---

# Tasks: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Input:** Design documents from `/specs/011-release-version-docs-sync/`
* **Prerequisites:** `plan.md`, `spec.md`, `research.md`, `data-model.md`, `quickstart.md`

## Format: `[ID] [P?] [Story] Description`

- **[P]:** Safe to execute in parallel across disjoint files and crates
- **[Story]:** Scenario label from `spec.md` (`US1`..`US4`)

## Phase 1: Workspace version lockstep (`US1`)

- [X] T001 [US1] Replace hardcoded `version = "0.12.0"`, `"0.12.1"`, and `"0.12.2"` with `version.workspace = true` across all 33 non-inheriting `crates/**/Cargo.toml` manifests (`crates/gpui-android/Cargo.toml` through `crates/gpui-win-foreign/Cargo.toml`)
- [X] T002 [US1] Add missing `[workspace.dependencies]` entries for `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-toolkit-cli`, `gpui-web-foreign`, and `gpui-win-foreign` (`version = "0.12"`) in `Cargo.toml`
- [X] T003 [US1] Refresh `Cargo.lock` via `cargo check --workspace` and verify `python3 scripts/sync_versions.py --check` exits `0` at `0.12.0`

## Phase 2: `gpui-release-gates` 0.12.0 evidence refresh (`US1`)

- [X] T004 [P] [US1] Update `0.11.8` evidence and `reviewed_on` (`2026-12-10` -> `2026-12-28`) plus test assertions in `crates/gpui-release-gates/src/publish_plan.rs`
- [X] T005 [P] [US1] Update `0.11.8` evidence and `reviewed_on` (`2026-12-10` -> `2026-12-28`) plus test assertions in `crates/gpui-release-gates/src/release_packaging.rs`
- [X] T006 [P] [US1] Update `0.11.8` evidence and `reviewed_on` (`2026-12-10` -> `2026-12-28`) plus test assertions in `crates/gpui-release-gates/src/release_notes.rs`
- [X] T007 [P] [US1] Update `0.11.8` evidence and `reviewed_on` (`2026-12-10` -> `2026-12-28`) plus test assertions in `crates/gpui-release-gates/src/release_qa.rs`
- [X] T008 [P] [US1] Update `reviewed_on` (`2026-12-10` -> `2026-12-28`) plus test assertions in `crates/gpui-release-gates/src/dependency_hygiene.rs`
- [X] T009 [US1] Verify `cargo test -p gpui-release-gates`, `cargo package --locked -p gpui-layout-expr`, and `cargo package --locked -p gpui-profiler` pass at `0.12.0`

## Phase 3: `gpui-toolkit` aggregate facade reconciliation (`US2`)

- [X] T010 [US2] Write failing manifest-completeness and new-feature resolution tests in `crates/gpui-toolkit/tests/feature_matrix.rs` covering `layout-expr`, `mesh`, `dataset-transformation`, `scene3d`, `charts-3d`, `toolkit-cli`, `foreign-parent`, `android`, `macos-platform-view`, `linux-foreign`, `win-foreign`, `web-foreign`, and explicit `EXCLUDED_APP_CRATES`
- [X] T011 [US2] Add feature flags and portable vs target-gated dependencies for the 11 omitted library crates in `crates/gpui-toolkit/Cargo.toml` while preserving `charts-core` minimal deps
- [X] T012 [US2] Add feature/target-gated `pub use` re-exports and update crate documentation (including explicit exclusion rationale for `gpui-hello-web`, `gpui-showcase`, and mobile host wrappers) in `crates/gpui-toolkit/src/lib.rs`
- [X] T013 [US2] Run `cargo test -p gpui-toolkit --all-features`, `cargo check -p gpui-toolkit --no-default-features --features charts-core`, `cargo tree -p gpui-toolkit --no-default-features --features charts-core` (asserting `gpui-scene3d`, `gpui-mesh`, `gpui-dataset-transformation`, `gpui-ui-kit`, and `gpui-release-gates` are absent), and individual feature matrix checks from `specs/011-release-version-docs-sync/quickstart.md`

## Phase 4: Unified `EditorTheme` Style Dictionary JSON schema (`US3`)

- [X] T014 [P] [US3] Update `crates/gpui-themes/Cargo.toml` (`[dev-dependencies]` `gpui-design-tools`) and add cross-crate `import_design_tokens`, `validate_design_tokens`, and `diff_design_tokens` round-trip tests plus updated JSON assertions in `crates/gpui-themes/src/theme/tests.rs`
- [X] T015 [P] [US3] Update `theme_build_check_and_targets` JSON assertions (`presets[0].tokens`) in `crates/gpui-toolkit-cli/tests/cli.rs`
- [X] T016 [US3] Update `EditorTheme::to_style_dictionary_json()` in `crates/gpui-themes/src/theme/token_export.rs` to emit `{"presets": [{"preset_id": "<id>", "tokens": [{"name": ..., "path": [...], "value": ..., "token_type": "color"}]}]}`
- [X] T017 [US3] Update `StyleDictionaryDocument` / `render_preset` in `crates/gpui-toolkit-cli/src/theme.rs` to emit the identical unified Style Dictionary JSON schema
- [X] T018 [US3] Run `cargo test -p gpui-themes`, `cargo test -p gpui-design-tools`, and `cargo test -p gpui-toolkit-cli`

## Phase 5: Documentation, safety policy, and spec synchronization (`US4`)

- [X] T019 [P] [US4] Update `TUTORIAL.md` and `docs/developer/rust.md` to remove the obsolete manual `gpui = ...` override step, update `0.11.2` -> `0.12.0`, document `gpui-scaffolder --template python-mobile` in Agent workflow, preserve `docs/developer/rust.md` hosted-site routes (`/showcase/`, `/px/`, `/d3rs/`, `/mesh/`, `../python/`) for `scripts/build_docs_site.py`, and add `**Date:**` / `**Version:**` headers plus `DOC-2` / `DOC-11` prose fixes to `TUTORIAL.md` so `audit_doc.py` exits `0`
- [X] T020 [P] [US4] Update `README.md` (`0.11.x` -> `0.12.x`, fix `./docs/safety.md` -> `./reviews/safety.md`, remove/replace broken `./MIGRATION.md` and `./qa.md` links, add `**Date:**` / `**Version:**` headers and resolve `DOC-2` / `DOC-11` issues so `audit_doc.py` exits `0`) and `AGENTS.md` (prepend `crates/` to the 12 unprefixed crate links, fix `crates/figma/DESIGN_SYSTEM_RULES.md`, keep `figma/CODE_CONNECT_MAPPINGS.md` intact, fix `px-showcase`, and replace the 3 broken doc links)
- [X] T021 [P] [US4] Synchronize `reviews/safety.md` with the 8 directory and 9 file entries in `scripts/qa_unsafe_policy.py`
- [X] T022 [P] [US4] Refresh stale crate versions, git refs, and counts in `crates/gpui-design/README.md`, `crates/gpui-design/AGENTS.md`, `crates/gpui-design-tools/README.md`, `crates/gpui-themes/AGENTS.md`, `crates/gpui-d3rs/README.md` (including line 164 upstream `zed.git` `gpui = "0.2.2"`), `crates/gpui-d3rs/AGENTS.md` (`0.11.4`), `crates/gpui-px/README.md`, `crates/gpui-px/AGENTS.md` (`0.11.2`), `crates/gpui-ui-kit/README.md` (`0.6.12` and legacy `sotf` git URL), `crates/gpui-ui-kit/AGENTS.md` (`0.11.3`), and `crates/gpui-ui-kit-macros/AGENTS.md` (`0.11.1`)
- [X] T023 [US4] Update `SPECS.md` and closed Track 1 GAP notes in `specs/001-foundation-governance/spec.md`, `specs/002-design-and-theming/spec.md`, `specs/005-charts-2d-and-d3/spec.md`, `specs/006-scientific-3d-mesh/spec.md`, and `specs/010-cli-scaffolder-showcases/spec.md`

## Phase 6: Final cross-workspace verification

- [X] T024 Run full Track 1 verification (`python3 scripts/sync_versions.py --check`, `just lint-host`, `just qa-scripts`, `python3 scripts/qa_docs_policy.py`, `just qa-release-contract`, `cargo test -p gpui-toolkit --all-features`, `cargo test -p gpui-themes`, `cargo test -p gpui-design-tools`, `cargo test -p gpui-toolkit-cli`, and `audit_doc.py` on `SPECS.md`, `TUTORIAL.md`, `README.md`, and all `specs/011-*` docs)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-cli"></a>**CLI** | Command-Line Interface, referring here to `gpui-toolkit-cli` and `gpui-design-tools` binaries. | [Phase 3: `gpui-toolkit` aggregate facade reconciliation](#phase-3-gpui-toolkit-aggregate-facade-reconciliation-us2) |
