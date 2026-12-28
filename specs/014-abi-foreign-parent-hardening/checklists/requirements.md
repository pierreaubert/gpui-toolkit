# Specification quality checklist: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Feature:** [specs/014-abi-foreign-parent-hardening/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Track 4 (`gpui-au` / `gpui-ios` `extern "C"` `bool` -> `u8` and headers, wait-free `gpui_au_parameter_set` and >256-instance `ParamTreeTable`, `WindowId` partitioning in `gpui-macos-platform-view`, and contract §16 `gpui-web-foreign` `ForeignRenderer` provider + DOM `paste`) from Tracks 1 through 3 and external `sotf-3rdparties` edits
- [x] Every target file path (`crates/gpui-au/`, `crates/gpui-ios/`, `crates/gpui-showcase/ios/`, `crates/gpui-macos-platform-view/`, `crates/gpui-web-foreign/`, `Justfile`) is verified against source inspection
- [x] Passes `writing-kit` (`audit_doc.py`) with zero reported issues
- [x] All mandatory SDK specification template sections and Annexes A through C are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 9 functional requirements (`FR-001` through `FR-009`) are deterministic and testable
- [x] All 5 success criteria (`SC-001` through `SC-005`) map to executable Cargo, `clang`, `just wasm-check`, or Python verification commands, with local `MetalToolchain` and read-only `sotf-3rdparties` blockers explicitly documented
- [x] Edge cases cover non-`0`/`1` C integers, >256-parameter audio-thread bursts, re-entrant observer updates, async WebGPU teardown races, and single-window platform-view fallback

## Readiness for planning { #readiness }

- [x] Architecture plan (`plan.md`), research (`research.md`), data model (`data-model.md`), contracts (`contracts/abi-and-web-provider.md`), quickstart (`quickstart.md`), and task breakdown (`tasks.md`) are ready for `$speckit-implement`

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling and data-layout contract across C, Swift, Objective-C, and Rust. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, C, Swift, and WASM surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
