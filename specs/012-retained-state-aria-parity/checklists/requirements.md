# Specification quality checklist: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Feature:** [specs/012-retained-state-aria-parity/spec.md](../spec.md)

## Content and SDK contract quality { #content-quality }

- [x] Scope boundaries isolate Track 2 (Partitions `004`, `005`, and `006` retained state, ARIA lifecycle, acoustics export, and `ColorScale::Custom(_)` GPU LUT) from Track 3 (`specs/013-*`) and Track 4 (`specs/014-*`)
- [x] All 14 `gpui-ui-kit` modules, 2+1 `gpui-audio-kit` modules, `UNKEYED_WINDOWS`, `AccessibilityTree` hooks, 6 `gpui-px::acoustics` builders, and 4 GPU/offscreen mesh colormap pipelines are grounded in source inspection
- [x] Passes `writing-kit` (`audit_doc.py`) with zero reported issues
- [x] All mandatory SDK specification template sections and Annexes A through C are completed

## Requirement completeness { #requirement-completeness }

- [x] Zero unresolved `[NEEDS CLARIFICATION]` markers remain
- [x] All 9 functional requirements (`FR-001` through `FR-009`) are deterministic and testable
- [x] All 5 success criteria (`SC-001` through `SC-005`) map to executable Cargo or QA commands, with local `MetalToolchain` blockers explicitly documented
- [x] Edge cases cover non-window `build*` and `focus_handle_for` compatibility, `gpui-fast` partial-frame retention, NaN/domain validation in acoustics SVG export, Naga WGSL uniformity, and `to_colormap_index()` Python parity

## Readiness for planning { #readiness }

- [x] Architecture plan (`plan.md`), research (`research.md`), data model (`data-model.md`), quickstart (`quickstart.md`), and task breakdown (`tasks.md`) are ready for `$speckit-implement`

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the accessibility tree and snapshot model in `gpui-ui-kit`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-gpu"></a>**GPU** | Graphics Processing Unit, executing `wgpu` and Metal shaders. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA texture or buffer sampled by mesh shaders. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-sdk"></a>**SDK** | Software Development Kit, referring here to the Rust public library surfaces of `gpui-toolkit`. | [Content and SDK contract quality](#content-quality) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders. | [Requirement completeness](#requirement-completeness) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used by portable `wgpu` mesh shaders. | [Requirement completeness](#requirement-completeness) |
