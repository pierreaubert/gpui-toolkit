# Specification quality checklist: Design system, token tooling, and theming

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Feature:** [specs/002-design-and-theming/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Partition `002` (`gpui-design`, `gpui-design-tools`, `gpui-themes`, and static Figma handoff artifacts) from Partition `001` governance, Partition `003` layout solving, and Partition `004` `gpui-ui-kit` runtime widget theming
- [x] Public Rust contracts, Cargo package versions (`0.12.2`, `0.12.0`, `0.12.1`), feature flags, 65-token export count, 8 design presets, 12 built-in theme presets, 5 terminal palettes, 4 token CLIs, 2 GUI binaries, and Figma mapping counts match `HEAD` (`4eb7665a`, workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 16 functional requirements (`FR-001` through `FR-016`) are deterministic and testable
- [x] All 6 success criteria (`SC-001` through `SC-006`) map to reproducible Cargo, Justfile, or Python verification commands
- [x] Edge cases cover validating constructors versus public-field mutations, atomic CLI writes versus non-atomic GUI saves, wraparound schedules, translucent contrast repair failures, and dual leaf-and-group W3C Design Tokens Community Group ([W3C DTCG](#glossary-dtcg)) nodes
- [x] Standing assumptions separate December 2026 fixes already landed at `HEAD` (`f86a50b6`, `7b439591`, `b126d5c0`, `2f53d38e`) from the 6 source-verified open audit gaps (`GAP-001` through `GAP-006`)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 have independent test targets (`gpui-design`, `gpui-design-tools`, `gpui-themes`, and `just qa-gpui-conformance`)
- [x] Ready for `$speckit-plan` when scheduling remediation work (such as `GAP-001` `gpui-design` feature split, `GAP-002` `#![forbid(unsafe_code)]` and JSON input caps, `GAP-003` Style Dictionary wire alignment between `gpui-themes` and `gpui-design-tools`, or `GAP-004` decoupling `ThemeEditor` from core theme data)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-dtcg"></a>**W3C DTCG** | World Wide Web Consortium Design Tokens Community Group JSON format using `$value` and `$type` leaf objects. | [Requirement completeness](#requirement-completeness) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, CLI, and Python public surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
