# Specification quality checklist: 2D charts, D3 primitives, and unstructured mesh plots

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.1
* **Feature:** [specs/005-charts-2d-and-d3/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries separate Partition `005` (`gpui-d3rs` / `d3rs` and `gpui-px`) from upstream foundation/UI partitions (`001` through `004`) and downstream 3D mesh/Python partitions (`006` and `007`)
- [x] Public Rust contracts, Cargo feature flags, module inventories, `unsafe` Metal allowlists, and `python-surface.toml` dispositions match `HEAD` (`4eb7665a`, workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 14 functional requirements (`FR-001` through `FR-014`) are deterministic and testable
- [x] All 6 success criteria (`SC-001` through `SC-006`) map to reproducible Cargo, Python, or `Justfile` QA commands
- [x] Edge cases cover checked `NaN`/infinite/budgeted inputs, positive log-scale domains, Windows DX12/software fallbacks, WebAssembly async WebGPU constraints, and multi-series Vello element identity
- [x] Standing assumptions and 6 source-verified audit gaps (`GAP-001` through `GAP-006`) exclude December 2026 historical review defects already fixed in `HEAD` (such as zero-copy `MetalVelloDraw`, `window.drop_image` eviction, `Weak::ptr_eq` GPU compute caching, 2D scatter grid-bin decimation, Wang front-chain `PackLayout`, and the 22 `gpui-px::express` builders)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 have independent headless, allocation-contract, visual, and Metal QA verification targets
- [x] Ready for `$speckit-plan` when scheduling remaining Partition `005` remediation work (`GAP-003` all-variant `MeshPlot` baselines, `GAP-004` `express`/`acoustics` capability, `to_svg`/`accessibility_summary`, and visual-manifest tracking, `GAP-005` version skew/`not(test)` exclusions, and `GAP-006` stale READMEs, with `GAP-001` and `GAP-002` resolved)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the public Rust and Python visualization surfaces of `gpui-d3rs` and `gpui-px`. | [Content and SDK contract quality](#content-quality) |
