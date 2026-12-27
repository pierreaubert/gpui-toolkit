# Specification quality checklist: Foreign-parent editor embedding

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Feature:** [specs/009-foreign-parent-embedding/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries separate Partition `009` (`gpui-foreign-parent`, `gpui-au`, `gpui-linux-foreign`, `gpui-win-foreign`, and `gpui-web-foreign`) from standalone app and native-child-view backends in Partition `008`
- [x] Public Rust contracts, C Application Binary Interface ([ABI](#glossary-abi)) exports (24 in `gpui-au`, 22 in `gpui-linux-foreign`, 9 in `gpui-win-foreign`), WebAssembly ([WASM](#glossary-wasm)) host exports, `AuFullState` wire format, and `scripts/qa_unsafe_policy.py` allowlists match baseline `3a6f15ee` (workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues across all three files
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 15 functional requirements (`FR-001` through `FR-015`) are deterministic and testable
- [x] All 5 success criteria (`SC-001` through `SC-005`) map to reproducible Cargo, `just`, C header, or native host fixture commands
- [x] Edge cases cover token exhaustion without wraparound, re-entrant attach cleanup, first-caller UI-thread affinity poisoning, non-finite inputs, oversized `AuFullState` buffers, and wrong-OS compilation stubs
- [x] All December 2026 review findings (`reviews/carbon-20261205.md` and `reviews/release-hardening-review.md`) and commit `2d9e05f2` were verified against current source code so only genuine remaining issues appear in `GAP-001` through `GAP-009`

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 have independent portable test targets (`gpui-foreign-parent`, `gpui-au`, `gpui-linux-foreign`, `gpui-win-foreign`, `gpui-web-foreign`) plus explicit target-host lifecycle harnesses
- [x] Ready for `$speckit-plan` when scheduling remediation work (such as `GAP-001` `gpui_web` §16 provider, `GAP-002` `gpui-au` `u8` C ABI migration, `GAP-004` `gpui_linux` fallible `resize_foreign`, or `GAP-005` automated DAW host smoke runs)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C calling convention and type layout exported by native foreign-parent crates. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, C ABI, and WASM embedding surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), the browser compilation target of `gpui-foreign-parent` and `gpui-web-foreign`. | [Content and SDK contract quality](#content-quality) |
