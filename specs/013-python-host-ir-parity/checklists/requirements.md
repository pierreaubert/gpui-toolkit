# Specification quality checklist: Standalone Python host, incremental IR patching, and parity manifest

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Feature:** [specs/013-python-host-ir-parity/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Track 3 (standalone `gpui-python-host`, persistent `asyncio` loop in `App.serve()` and `--gpui-serve` in `App.run()`, incremental in-place IR patching in `apply_patch_message`, and `python-surface.toml` classification of the 8 missing crates plus `gpui-px` symbols) from Track 4 (`specs/014-*`) and remaining `gpui-d3rs` symbols
- [x] All host entrypoints (`bin/host.rs`, `bin/showcase.rs`, `src/host_view.rs`, `bin/showcase/python.rs`, `bin/showcase/python_ir_showcase.rs`), IR modules (`src/ui_ir.rs`, `src/session.rs`), Python runtime modules (`app.py`, `capabilities.py`), and validation scripts (`check_python_surface.py`, `check_python_v2_surface.py`, `generate_python_capabilities.py`) are grounded in source inspection
- [x] Passes `writing-kit` (`audit_doc.py`) with zero reported issues
- [x] All mandatory SDK specification template sections and Annexes A through C are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 9 functional requirements (`FR-001` through `FR-009`) are deterministic and testable
- [x] All 5 success criteria (`SC-001` through `SC-005`) map to executable Cargo, Python `unittest`, or parity script commands, with local `MetalToolchain` blockers explicitly documented
- [x] Edge cases cover `--gpui-serve` mmap credential delivery, `asyncio` shutdown with background tasks, `TableRows` invalidation under container reallocation, incremental depth/node-cap enforcement, and frozen rustdoc inventory constraints

## Readiness for planning { #readiness }

- [x] Architecture plan (`plan.md`), research (`research.md`), data model (`data-model.md`), quickstart (`quickstart.md`), and task breakdown (`tasks.md`) are ready for `$speckit-implement`

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI (`PythonAppIr`) and scene schema rendered by `gpui-python-runtime`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust and Python runtime surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
