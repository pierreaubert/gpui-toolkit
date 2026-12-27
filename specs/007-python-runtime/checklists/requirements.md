# Specification quality checklist: Retained IR and Python runtime

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Feature:** [specs/007-python-runtime/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Partition `007` (`gpui-python-runtime`, `gpui-python-mobile-ios`, `gpui-python-mobile-android`, `python/gpui_toolkit/`, and `python-surface.toml`) from widget, charting, scientific-mesh, and platform-backend partitions (`004`, `005`, `006`, `008`, `009`)
- [x] Reflects commit `4eb7665a` (`host-view` feature, `src/host_view.rs`, `UiNode::CustomSlot`, `CustomSlotRenderer`, `InProcessHostHandle`, `new_in_process_session`, `PythonIrShowcase::new_in_process*`, and `chromeless_embedded` mode)
- [x] Public Rust contracts, wire schemas, byte/count caps, PyO3 extension inventory (`326` functions, `28` classes), Python exports (`37` `.py` modules, `30` `__all__` submodules, `42` Python test modules, `33` `mesh_api` filter ops), and `python-surface.toml` counts match `HEAD` (`3a6f15ee`, workspace `0.12.0`)
- [x] Passes `writing-kit` (`human-readable-docs` + `precise-technical-writing` + `audit_doc.py`) with zero reported issues
- [x] All mandatory Software Development Kit ([SDK](#glossary-sdk)) specification template sections are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 14 functional requirements (`FR-001` through `FR-014`) are deterministic, bounded, and testable
- [x] All 6 success criteria (`SC-001` through `SC-006`) map to reproducible Cargo, `pytest`, or Python quality-assurance commands
- [x] Edge cases cover inbound/outbound queue budgets, malformed or future schema rejection, generation-scoped leases, read-only `0600` `mmap` security checks, detached embedded thread drops, and Android manifest path-traversal validation
- [x] Every historical finding from `reviews/carbon-20261205.md` (§7) and `reviews/release-hardening-review.md` was verified against `HEAD` (`3a6f15ee`), excluding already-fixed items (`PythonSessionWake`, `MappedDatasetPayload`, `_native.fnv1a_64`, Intermediate Representation ([IR](#glossary-ir)) recursion/duplicate-ID caps, `5889cd72`, `d9ed90ba`, `a80997ec`, `python_extension.rs` Rust tests, keyed `UniformList` tables, and Android `PARKED_EMBEDDED_SESSION`) and recording 6 verified open gaps (`GAP-001` through `GAP-006`)

## Readiness for planning { #readiness }

- [x] Scenarios P1 and P2 have independent Cargo and `pytest` verification targets
- [x] Ready for `$speckit-plan` when scheduling Partition `007` remediation work (`GAP-001` chromeless Python desktop `App` mode, `GAP-002` persistent `asyncio` loop and desktop bootstrap, `GAP-003` incremental patching and zero-copy Arrow/NumPy ingest, or `GAP-004` `python-surface.toml` parity closure)

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned declarative UI and scene schema rendered by `gpui-python-runtime`. | [Requirement completeness](#requirement-completeness) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust retained-IR host library and `gpui_toolkit` Python package surface. | [Content and SDK contract quality](#content-quality) |
