# Specification quality checklist: CLI, scaffolder, component lab, and showcases

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Feature:** [specs/010-cli-scaffolder-showcases/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries separate Partition `010` (`gpui-toolkit-cli`, `gpui-scaffolder`, `gpui-component-lab`, `gpui-showcase`, mobile showcase hosts, `TUTORIAL.md`, `docs/demos/`, and `docs/developer/`) from upstream library partitions `001` through `009`
- [x] Public Rust contracts, CLI envelopes, `ERR_*` codes, scaffolder dependency pins, story/section inventories, and mobile FFI symbols match `HEAD` (`3a6f15ee`, workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All `18` functional requirements (`FR-001` through `FR-018`) are deterministic and testable
- [x] All `7` success criteria (`SC-001` through `SC-007`) map to reproducible Cargo, CLI, Python, or Just commands
- [x] Edge cases cover path traversal, reversed catalog markers, bounded config/story reads, cache isolation, overwrite refusal, symlink refusal, `--force` directory re-checking, shell-free child command parsing, blank-frame rejection, empty parent guards, and hidden-animation teardown
- [x] Standing assumptions and `9` source-verified open gaps (`GAP-001` through `GAP-009`, including Track D dependency closure decision) are recorded, reflecting hardening resolved at `3a6f15ee` (`#![forbid(unsafe_code)]`, Android `catch_unwind`, bounded file reads, `theme build --check` exit code `1`, `atomic_write` monotonic counter, reversed `init` markers, `eject` symlink refusal + `issues_url`, empty-parent guards, `DESIGN_SYSTEM_CACHE` fallback, and order-independent `gpui-showcase` CLI parsing)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 map to isolated crate test suites and headless CLI gates
- [x] Ready for `$speckit-plan` when scheduling remaining Partition `010` remediation work (such as `GAP-002` tutorial and docs sync to `0.12.0`, `GAP-003` scaffolder CI/SDK alignment, `GAP-004` cross-platform visual capture, or `GAP-009` Track D CLI dependency closure decision)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, CLI, scaffolder, and visual-testing surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
