# Specification quality checklist: Mobile, web, and platform-view backends

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Feature:** [specs/008-mobile-and-web-backends/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries separate Partition `008` (`gpui-ios`, `gpui-android`, `gpui-macos-platform-view`, `gpui-miniapp`, and `gpui-hello-web`) from desktop foreign-parent audio plugin bindings in Partition `009` and language/showcase shells in Partitions `007` and `010`
- [x] Public Rust APIs, C Application Binary Interface ([ABI](#glossary-abi)) exports (31 app + 7 foreign in `gpui-ios`), Java Native Interface ([JNI](#glossary-jni)) bridges, Cargo feature flags, and unsafe-policy boundaries match baseline `3a6f15ee` (workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 14 functional requirements (`FR-001` through `FR-014`) are deterministic and testable
- [x] All 4 success criteria (`SC-001` through `SC-004`) map to reproducible Cargo, `just`, or Python QA commands
- [x] Edge cases cover `UIScene` primary-scene claims, foreign-parent lease-deferred teardown, Android activity recreation and surface loss, Android platform-view touch hit-testing, cross-thread foreign destroy, stale macOS frame pruning, corrupt `MiniApp` state files, and non-WebGPU browser fallbacks
- [x] Standing assumptions separate resolved December 2026 review and `3a6f15ee` hardening fixes from the remaining source-verified open gaps (`GAP-001`, `GAP-003` through `GAP-006`, with `GAP-002` resolved)

## Readiness for planning { #readiness }

- [x] Host-runnable P1 and P2 scenarios have independent test targets covering `gpui-ios`, `gpui-android`, `gpui-macos-platform-view`, `gpui-miniapp`, and `gpui-hello-web` without requiring physical mobile devices
- [x] Target-specific simulator, emulator, and WebAssembly ([WASM](#glossary-wasm)) browser gates are recorded separately from compile checks in alignment with `gpui_release_gates::platform_capability_matrix()`
- [x] Ready for `$speckit-plan` when scheduling remediation work (such as `GAP-001` Swift+Rust `u8` ABI migration and multi-window frame keys, or `GAP-003` browser DOM accessibility)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C-compatible binary calling contract exported by `gpui-ios` and `gpui-macos-platform-view`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-jni"></a>**JNI** | Java Native Interface, the native bridge exporting `Java_dev_gpui_mobile_*` entry points in `gpui-android`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust, C ABI, JNI, and browser library surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU browsers via `gpui_web`, `gpui-miniapp`, and `gpui-hello-web`. | [Readiness for planning](#readiness) |
