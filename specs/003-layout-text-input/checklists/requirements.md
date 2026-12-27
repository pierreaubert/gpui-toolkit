# Specification quality checklist: Layout expressions, constraint solver, multiline text, and keybindings

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Feature:** [specs/003-layout-text-input/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries separate Partition `003` (`gpui-layout-expr`, `gpui-builder`, `gpui-pretext`, `gpui-keybinding`) from downstream macro/widget (`004`), visualization (`005`), Python runtime (`007`), platform (`008`), and CLI (`010`) partitions
- [x] Public Rust contracts, grammar registry tables, parser caps, solver freeze algorithms, cache budgets, and `python-surface.toml` dispositions match baseline `3a6f15ee` plus Track B/C hardening (workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues across `spec.md`, `contracts/public-api.md`, and `checklists/requirements.md`
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 20 functional requirements (`FR-001` through `FR-020`) are deterministic and testable
- [x] All 8 success criteria (`SC-001` through `SC-008`) map to reproducible Cargo, allocation-budget, proptest, fuzz, benchmark, or WASM commands
- [x] Edge cases cover input byte and repeat caps (`MAX_INPUT_BYTES = 256 KiB`, `MAX_EXPANDED_NODES = 4096`), programmatic depth caps (`MAX_DEPTH = 256`), non-finite float sanitization, unclamped collapse deficit tracking, wide-container `Flex` sorting, unkeyed `TextMeasure` address reuse, soft-hyphen/pending-break cursor rewinding, 64 KiB thread-local scratch caps plus 4 MiB `PREPARE_MEASURE_CACHE`, bounded JSON overrides, `HINTS_REV_CACHE` ABA fingerprinting, and Vim bare-key case preservation
- [x] Standing assumptions and 6 source-verified audit gaps (`GAP-001` through `GAP-006`) track resolved status (`GAP-001` resolved, `GAP-002`/`GAP-003`/`GAP-004` partially resolved) without conflating historical review items already fixed through `3a6f15ee` (such as commits `7bed2bb9`, `4d068ce3`, `c937b0de`, `12f03fb6`, `f1fe05bf`, `8e255a89`, `9ef0a594`, `8c96218f`, and `eaf04ff9`)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 each name independent crate test suites, allocation contracts, property tests, or WASM smoke tests
- [x] Ready for `$speckit-plan` when scheduling remaining remediation work (wide-fractional O(F^2) scaling in `GAP-003`, platform text-comparator artifacts and visual bidi reordering in `GAP-004`, `KeyConflict::context` in `GAP-005`, and registry publication waves in `GAP-006`)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust and Python public library surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
