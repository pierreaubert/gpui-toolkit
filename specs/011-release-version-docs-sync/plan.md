# Implementation plan: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `011-release-version-docs-sync`
* **Specification:** `specs/011-release-version-docs-sync/spec.md`

## Summary { #summary }

Feature `011` executes Track 1 of the `gpui-toolkit` backlog (`SPECS.md` v1.3.0) across four coordinated workstreams:

1. Migrate all 33 hardcoded package manifests under `crates/` to `version.workspace = true` (`0.12.0`), refresh `Cargo.lock`, and update `gpui-release-gates` evidence (`0.11.8` / `2026-12-10` -> `0.12.0` / `2026-12-28`).
2. Reconcile the 11 omitted library crates in `crates/gpui-toolkit/{Cargo.toml,src/lib.rs}` (`layout-expr`, `mesh`, `dataset-transformation`, `scene3d`, `charts-3d`, `toolkit-cli`, `foreign-parent`, `android`, plus OS-gated `macos-platform-view`, `linux-foreign`, `win-foreign`, `web-foreign`), add missing `[workspace.dependencies]` entries in root `Cargo.toml`, and document excluded app/host crates while validating completeness in `crates/gpui-toolkit/tests/feature_matrix.rs`.
3. Unify `EditorTheme::to_style_dictionary_json()` (`crates/gpui-themes/src/theme/token_export.rs`) and `gpui-toolkit-cli` (`crates/gpui-toolkit-cli/src/theme.rs`) onto the `{"presets": [{"preset_id": ..., "tokens": [..., "token_type": ...]}]}` schema accepted by `gpui-design-tools`.
4. Synchronize `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, stale crate README/AGENTS files, `SPECS.md`, and affected baseline specs (`001`, `002`, `005`, `006`, `010`).

## Technical context { #technical-context }

- **Language and MSRV:** Rust 2024 edition (`rust-version = "1.100"`), Python 3.12+ (`scripts/sync_versions.py`, `scripts/qa_docs_policy.py`, `scripts/qa_unsafe_policy.py`)
- **Affected workspace crates:** All 38 workspace members (`Cargo.toml` version inheritance), plus code/tests in `gpui-release-gates`, `gpui-toolkit`, `gpui-themes`, `gpui-design-tools`, and `gpui-toolkit-cli`
- **External and fork dependencies:** Zero new dependencies added (`sotf-3rdparties` remains pinned at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395`)
- **Target platforms:** macOS, Linux, Windows, iOS, tvOS, Android, `wasm32` WebGPU, and foreign-parent hosts
- **Testing and QA lanes:** `python3 scripts/sync_versions.py --check`, `cargo test -p gpui-release-gates`, `cargo test -p gpui-toolkit --all-features`, `cargo check -p gpui-toolkit --no-default-features --features charts-core`, `cargo test -p gpui-themes`, `cargo test -p gpui-design-tools`, `cargo test -p gpui-toolkit-cli`, `just qa-release-contract`, `just lint-host`, `just qa-scripts`, and `python3 scripts/qa_docs_policy.py`
- **Performance and allocation goals:** Preserve single-pass zero-intermediate-DOM serialization in `EditorTheme::to_style_dictionary_json()` and zero-allocation `const fn` report accessors in `gpui-release-gates`
- **Distribution lane impact:** Keeps wave-1 `crates.io` readiness (`gpui-layout-expr` and `gpui-profiler` with inherited `0.12.0` version) and `publish = false` on all internal, deferred, and source-beta crates

## Constitution check { #constitution-check }

| Gate | Requirement | Status (`PASS` / `N/A` / `VIOLATION`) | Notes |
| :--- | :--- | :--- | :--- |
| `CONST-01` | Native GPUI elements and stable `ElementId` values | N/A | No UI element tree or `ElementId` behavior changes |
| `CONST-02` | Explicit `window.drop_image` and window-scoped state | N/A | No texture or widget-cache lifecycle changes |
| `CONST-03` | Single `sotf-3rdparties` rev and vendored-patch manifest sync | PASS | Pin `e2bd32ed` unchanged and `vendored_patch_manifest()` preserved |
| `CONST-04` | Ordered `publish_plan` locked dry-run compliance | PASS | Wave-1 `cargo package --locked` verified at `0.12.0` and deferred blockers retained |
| `CONST-05` | `#![forbid(unsafe_code)]` or `qa_unsafe_policy.py` allowlist | PASS | All touched Rust crates keep `#![forbid(unsafe_code)]` and zero new `unsafe` |
| `CONST-06` | Total, panic-safe, non-blocking FFI boundaries | N/A | No FFI entrypoints added or altered |
| `CONST-07` | Capabilities separated from executed platform evidence | PASS | `platform_capability_matrix()` evidence flags remain strictly honest |
| `CONST-08` | Zero blocking GPU polls or native clocks on `wasm32` | PASS | Portable new facade features stay WASM-safe and OS crates stay target-gated |
| `CONST-09` | `gpui-toolkit-cli` `--json` envelope and `manifest --json` drift test | PASS | `theme build` CLI JSON envelope unchanged while written token file schema unifies |
| `CONST-10` | Input byte, depth, and allocation bounds on parsers/IO | PASS | `gpui-design-tools` `MAX_DESIGN_JSON_BYTES` bounds unchanged |
| `CONST-11` | `AllocationBudget` and Criterion baseline compliance | N/A | No hot-path rendering or simulation code modified |
| `CONST-12` | `python-surface.toml` disposition and IR validation | PASS | No Python IR or Rust public symbol removals |

## Project structure { #project-structure }

### Specification artifacts

```text
specs/011-release-version-docs-sync/
├── spec.md              # Track 1 feature specification
├── plan.md              # Implementation plan
├── research.md          # Phase 0 findings across versions, gates, facade, schema, docs
├── data-model.md        # Feature matrix and unified Style Dictionary JSON contract
├── quickstart.md        # Verification commands
├── checklists/
│   └── requirements.md  # Specification quality checklist
└── tasks.md             # Ordered Track 1 implementation tasks
```

### Workspace source layout

```text
Cargo.toml                                     # Workspace dependencies + 0.12.0 root
crates/*/Cargo.toml                            # 33 manifests -> version.workspace = true
crates/gpui-release-gates/src/*.rs             # 0.12.0 / 2026-12-28 metadata sync
crates/gpui-toolkit/{Cargo.toml,src/lib.rs}    # Reconciled 30-library facade
crates/gpui-toolkit/tests/feature_matrix.rs    # Exhaustive stability-manifest parity tests
crates/gpui-themes/{Cargo.toml,src/theme/*.rs} # Unified Style Dictionary JSON + dev-dep test
crates/gpui-toolkit-cli/src/theme.rs           # Unified theme build JSON + CLI tests
TUTORIAL.md, README.md, AGENTS.md, SPECS.md    # Synchronized docs and valid links
reviews/safety.md, docs/developer/rust.md      # Synchronized safety policy and Rust guide
```

## Complexity and exception tracking { #complexity-tracking }

No constitutional violations exist.

| Gate | Justification | Simpler alternative rejected because | Removal condition |
| :--- | :--- | :--- | :--- |
| `-` | `-` | `-` | `-` |

---

## Annex A: Phase deliverables and verification commands { #annex-a-deliverables }

| Phase | Artifact or check | Command |
| :--- | :--- | :--- |
| Phase 0 | `research.md` | Source inspection and `scripts/sync_versions.py --check` |
| Phase 1 | `data-model.md`, `quickstart.md`, `plan.md` | `python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/011-release-version-docs-sync/plan.md` |
| Phase 2 | `tasks.md` and implementation | `python3 scripts/sync_versions.py --check && cargo test -p gpui-release-gates && cargo test -p gpui-toolkit --all-features && cargo test -p gpui-themes && cargo test -p gpui-toolkit-cli` |

## Annex B: Glossary and acronyms { #annex-b-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Technical context](#technical-context) |
