# Implementation plan: [FEATURE OR SUBSYSTEM]

* **Author:** [AUTHOR]
* **Date:** [YYYY-MM-DD]
* **Version:** 0.1.0
* **Branch / partition:** `[###-feature-name]`
* **Specification:** `specs/[###-feature-name]/spec.md`

## Summary { #summary }

[State the primary requirement from `spec.md` and the concrete technical design chosen across the affected `gpui-toolkit` crates.]

## Technical context { #technical-context }

- **Language and MSRV:** Rust 2024 edition (`rust-version = "1.100"`), Python 3.12+ when touching `gpui-python-runtime`
- **Affected workspace crates:** `[crates/gpui-...]`
- **External and fork dependencies:** `[workspace dependencies, verifying zero new git sources outside sotf-3rdparties]`
- **Target platforms:** `[macOS, Linux, Windows, iOS, tvOS, Android, wasm32 WebGPU, foreign-parent hosts]`
- **Testing and QA lanes:** `[cargo test -p <crate>, just lint-host, just qa-api, just qa-visual, just wasm-check, etc.]`
- **Performance and allocation goals:** `[60 fps / <16 ms frame budget, AllocationBudget limits, asymptotic complexity bounds]`
- **Distribution lane impact:** `[crates.io wave 1, deferred-registry, source-beta, support-tooling, or experimental/internal]`

## Constitution check { #constitution-check }

Evaluate every gate from `.specify/memory/constitution.md` before Phase 0 research and again after Phase 1 design.

| Gate | Requirement | Status (`PASS` / `N/A` / `VIOLATION`) | Notes |
| :--- | :--- | :--- | :--- |
| `CONST-01` | Native GPUI elements and stable `ElementId` values | [PASS] | |
| `CONST-02` | Explicit `window.drop_image` and window-scoped state | [PASS] | |
| `CONST-03` | Single `sotf-3rdparties` rev and vendored-patch manifest sync | [PASS] | |
| `CONST-04` | Ordered `publish_plan` locked dry-run compliance | [PASS] | |
| `CONST-05` | `#![forbid(unsafe_code)]` or `qa_unsafe_policy.py` allowlist | [PASS] | |
| `CONST-06` | Total, panic-safe, non-blocking FFI boundaries | [PASS] | |
| `CONST-07` | Capabilities separated from executed platform evidence | [PASS] | |
| `CONST-08` | Zero blocking GPU polls or native clocks on `wasm32` | [PASS] | |
| `CONST-09` | `gpui-toolkit-cli` `--json` envelope and `manifest --json` drift test (sibling CLIs document own schemas) | [PASS] | |
| `CONST-10` | Input byte, depth, and allocation bounds on parsers/IO | [PASS] | |
| `CONST-11` | `AllocationBudget` and Criterion baseline compliance | [PASS] | |
| `CONST-12` | `python-surface.toml` disposition and IR validation | [PASS] | |

## Project structure { #project-structure }

### Specification artifacts

```text
specs/[###-feature]/
├── spec.md              # Subsystem or feature specification
├── plan.md              # Implementation plan (/speckit-plan output)
├── research.md          # Phase 0 design and dependency research
├── data-model.md        # Phase 1 types, state machines, and IR schemas
├── quickstart.md        # Phase 1 verification and usage walkthrough
├── contracts/           # Phase 1 public Rust traits, CLI JSON, or C ABI headers
└── tasks.md             # Phase 2 ordered task breakdown (/speckit-tasks output)
```

### Workspace source layout

```text
crates/
└── gpui-[crate]/
    ├── Cargo.toml
    ├── src/
    ├── tests/
    ├── benches/
    └── examples/
```

## Complexity and exception tracking { #complexity-tracking }

 Populate this table only when a `Constitution check` row reports `VIOLATION`.

| Gate | Justification | Simpler alternative rejected because | Removal condition |
| :--- | :--- | :--- | :--- |
| `-` | `-` | `-` | `-` |

---

## Annex A: Phase deliverables and verification commands { #annex-a-deliverables }

| Phase | Artifact or check | Command |
| :--- | :--- | :--- |
| Phase 0 | `research.md` | Document audit and TokenSave / source inspection |
| Phase 1 | `data-model.md`, `contracts/`, `quickstart.md` | `python3 ~/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/[###-feature]/plan.md` |
| Phase 2 | `tasks.md` and implementation | `cargo test -p <crate> && just lint-host && just qa-scripts` |

## Annex B: Glossary and acronyms { #annex-b-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Technical context](#technical-context) |
