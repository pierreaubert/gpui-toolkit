# Specification quality checklist: Design system, token tooling, and theming

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.1.0
* **Feature:** [specs/002-design-and-theming/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Partition `002` (`gpui-design`, `gpui-design-tools`, `gpui-themes`, and static Figma handoff artifacts) from Partition `001` governance, Partition `003` layout solving, and Partition `004` `gpui-ui-kit` runtime widget theming
- [x] Public Rust contracts, Cargo package versions (`0.12.2`, `0.12.0`, `0.12.1`), feature flags, 65-token export count, 8 design presets, 12 built-in theme presets (including the `MacosDark`/`MacosLight` `4.02:1` native accent exception), 5 terminal palettes, 4 token CLIs, 2 GUI binaries, and Figma mapping counts match baseline `af9f8b02` plus Track A/B/C remediation (workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 16 functional requirements (`FR-001` through `FR-016`) are deterministic and testable
- [x] All 6 success criteria (`SC-001` through `SC-006`) map to reproducible Cargo, Justfile, or Python verification commands
- [x] Edge cases cover constructor finiteness qualifications versus public-field mutations, the `MacosDark`/`MacosLight` native accent contrast exception, atomic CLI writes versus non-atomic GUI saves, wraparound schedules, translucent contrast repair fallbacks, and dual leaf-and-group W3C Design Tokens Community Group ([W3C DTCG](#glossary-dtcg)) nodes
- [x] Standing assumptions separate resolved December 2026 and Track B/C fixes (`CONST-05`, `CONST-10` byte/schema caps, `P002-F05`/`F06`/`F07`/`F08`/`F11`/`F12`/`F15`) from open audit gaps (`GAP-001`, `GAP-003`, `GAP-004`, remaining `GAP-005`, `GAP-006`, and Track D decision `GAP-007` on `CONST-09` sibling CLI envelopes)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 have independent test targets (`gpui-design`, `gpui-design-tools`, `gpui-themes`, and `just qa-gpui-conformance`)
- [x] Ready for `$speckit-plan` when scheduling remaining remediation work (such as `GAP-001` `gpui-design` feature split, `GAP-003` Style Dictionary wire alignment between `gpui-themes` and `gpui-design-tools`, `GAP-004` decoupling `ThemeEditor` from core theme data, or Track D `GAP-007` `CONST-09` CLI envelope alignment)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-dtcg"></a>**W3C DTCG** | World Wide Web Consortium Design Tokens Community Group JSON format using `$value` and `$type` leaf objects. | [Requirement completeness](#requirement-completeness) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, CLI, and Python public surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
