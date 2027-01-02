---
name: ux-guidelines
description: "Specify, design, audit, and review desktop, mobile, tray, and audio-plugin user interfaces and UX workflows across gpui-toolkit and all_of_sotf using Spec-Kit UI contracts (contracts/ui-contract.md), pro-audio density rules, honest signifiers, and multi-viewport LayoutOracle verification."
---

# UX guidelines and UI specification workflow

* **Author:** Pierre F. Aubert
* **Date:** 2026-12-31
* **Version:** 2.0

Replace subjective visual guesswork with explicit behavioral contracts, pro-audio information density, unambiguous affordances, and multi-viewport geometric verification. Adapted from Don Norman (*Design of Everyday Things*), Steve Krug (*Don't Make Me Think*), Edward Tufte (quantitative display integrity), and Web Content Accessibility Guidelines ([WCAG](#glossary-wcag)) 2.5.8. Full audit rubrics and the `contracts/ui-contract.md` checklist appear in [references/rubric-and-ui-contract.md](./references/rubric-and-ui-contract.md).

## 1. Honest signifiers, affordances, and state feedback { #signifiers }

* **Active accent means engaged:** Reserve primary accent fills strictly for active, enabled, or playing states. Boolean settings use neutral `Toggle` switches when off and never two-segment `Off`/`On` button sets where a selected `Off` lights up in accent color.
* **Prevent invalid choices upfront:** Disable or filter incompatible options (for example, channel-count-incompatible Digital Signal Processing ([DSP](#glossary-dsp)) plugins in a stereo rack) with a clear reason tooltip rather than allowing selection and showing a developer error string.
* **Never masquerade missing data as `0.0`:** Uncomputed, pending, or unavailable metrics (`Option::None` preference scores, cold peak latches, unsupported hardware telemetry) render `"--"` or an explicit status badge, never `0.0`.
* **Preserve dirty user input on failure:** Failed exports, rejected Room Equalization ([RoomEQ](#glossary-roomeq)) applies, or transient network errors display an inline `theme.error` recovery banner with `Retry` while preserving every user-entered parameter.

## 2. Navigation, hierarchy, and copy discipline { #navigation }

* **Two-bar navigation ceiling:** Display at most two navigation levels simultaneously (for example, collapsible sidebar rail plus one underline `Tabs` bar or wizard stepper). Never stack a sidebar, two tab strips, and a step list on one screen.
* **Single canonical vocabulary:** Every destination and feature uses one exact name across the sidebar, command palette, keyboard-shortcut preferences, and breadcrumbs.
* **Sentence-case copy and progressive disclosure:** Use sentence case for all titles, section headers, eyebrows, and buttons, preserving uppercase only for established acronyms (`LUFS`, `FIR`, `IIR`, `HRTF`, `SOFA`, `MIDI`, `SPL`, `EQ`, `VU`, `dB`). Keep plugin title headers single-row by moving secondary detector, timing, or routing controls into named `Accordion` disclosures (`Accordion::new_named`).

## 3. Desktop pro-audio density and responsive breakpoints { #density }

* **Eliminate nested card borders:** Group related controls with tonal surface contrast and 4 px grid whitespace (`d.inset_sm..lg`, `d.section`) rather than borders inside borders. Keep top/bottom chrome at or below `22%` of vertical window height at `1440x900`.
* **Design for all four canonical viewports and `1.5x` zoom:**
  1. **Phone (`390x844`, `AppleHig` / `Material3`):** Single-column vertical flow, bottom navigation, formatted units (`100%`, `Hz`/`kHz`), and touch targets at least `24x24 px` (`44 pt` preferred).
  2. **Compact desktop (`1000x700`):** Auto-collapse navigation to the `3.75rem` icon rail, keep primary `KeepVisible` plugin controls accessible without horizontal clip, and prevent transport-footer title/timestamp overlap.
  3. **Standard desktop (`1440x900`):** Two-column album/hero tables with left-aligned single-line rows and right-aligned tabular durations (`Text::numeric`).
  4. **Wide desktop (`2560x1440`):** Media grids add columns and distribute residual gap evenly with left-aligned edges (`desktop_shelf_row_layout`), whereas wizard and reading workflows cap prose/forms at `72rem` and derive child chart widths from `workflow_content_width_px` so right axes never clip.

## 4. Quantitative chart and real-time meter integrity { #charts }

* **Explicit units and full reference domains:** Every axis carries units (`Hz`/`kHz`, `dB`, `ms`, `deg`). Speaker and room acoustic review plots always render the full `20 Hz..=20 kHz` reference domain even when solver filter placement is restricted to a narrower band.
* **Collision-free legends, ticks, and IDs:** Place legends at `LegendPosition::Bottom` on dual-axis plots so secondary Y titles (`DI (dB)`) have full right-margin clearance, scale Y-axis tick counts to `plot_height`, assign unique `.id(format!(...))` keys to every chart instance, and apply `tnum` tabular numerals to all live readouts.

## 5. Spec-Kit UI contract and verification procedure { #workflow }

1. **Before coding a UI feature:** Complete `contracts/ui-contract.md` from `.specify/templates/ui-contract-template.md`, specifying the pure `ViewModel`, five-state matrix (`Empty`, `Loading`, `Populated`, `Overflow 1.5x + Pseudo`, `Error`), four-viewport table, layout invariants, and `dev_track` / `ElementId` / ARIA contract.
2. **Before finishing any UI task:** Run `design_token_check.py`, run `LayoutOracle` geometry tests (`screen_geometry_matrix_tests`, `plugins-gpui`, or `sotf-tray`), capture seeded multi-viewport screenshots via `plugin_visual_review --seeded --check-layout`, and inspect the rendered PNGs against the five-point rubric in [references/rubric-and-ui-contract.md](./references/rubric-and-ui-contract.md).

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Expansion and definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-dsp"></a>**DSP** | Digital Signal Processing. Real-time audio filtering, dynamics, spatialization, and analysis algorithms. | [Section 1](#signifiers) |
| <a id="glossary-roomeq"></a>**RoomEQ** | Room Equalization. Multi-channel acoustic measurement and filter optimization workflow. | [Section 1](#signifiers) |
| <a id="glossary-wcag"></a>**WCAG** | Web Content Accessibility Guidelines. Contrast (`>= 4.5:1`) and minimum target size (`>= 24x24 px`) standards. | [Header](#signifiers) |
