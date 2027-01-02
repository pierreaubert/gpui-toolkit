---
name: gpui-toolkit
description: "Build, refactor, and test native GPUI applications, audio plugin UIs, charts, and components across gpui-toolkit and all_of_sotf using reusable crates, zoom-safe design tokens, unique loop ElementIds, design_token_check.py, and LayoutOracle."
---

# GPUI Toolkit workflow and engineering guide

* **Author:** Pierre F. Aubert
* **Date:** 2026-12-31
* **Version:** 2.0

Compose User Interface ([UI](#glossary-ui)) surfaces from existing GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit crates rather than writing bespoke buttons, inputs, charts, layout math, keybinding registries, or audio controls. Detailed component maps and side-by-side anti-patterns appear in [references/patterns-and-anti-patterns.md](./references/patterns-and-anti-patterns.md).

## 1. Discovery and crate selection { #discovery }

1. Query TokenSave (`tokensave_context` or `tokensave_search`) before scanning source trees.
2. Query the machine-readable toolkit catalog when inspecting props, templates, or layout expressions:
   ```bash
   cargo run --manifest-path /Volumes/home_tmp/src/gpui-toolkit/Cargo.toml -p gpui-toolkit-cli -- manifest --json
   cargo run --manifest-path /Volumes/home_tmp/src/gpui-toolkit/Cargo.toml -p gpui-toolkit-cli -- component Button --props --json
   cargo run --manifest-path /Volumes/home_tmp/src/gpui-toolkit/Cargo.toml -p gpui-toolkit-cli -- search slider --json
   ```
3. Pick the owning crate by responsibility:
   * **`gpui-ui-kit`:** Core controls (`Button`, `IconButton`, `Select`, `Toggle`, `Checkbox`, `Input`, `NumberInput`, `Slider`, `ParamSlider`, `ButtonSet`, `Tabs`, `Accordion`, `Dialog`, `ConfirmDialog`, `Popover`, `Menu`, `Table`, `Badge`, `Progress`, `EmptyState`, `Alert`, `Tooltip`, `Text`, `Heading`), `AccessibilityTree`, and `LayoutOracle`.
   * **`gpui-audio-kit` and `plugins-gpui`:** Audio and Digital Signal Processing ([DSP](#glossary-dsp)) controls (`Potentiometer`, `VerticalSlider`, `VolumeKnob`, `VuMeter`, `AudioDesignTokens`, meter themes, scale ticks, and `PluginViewHost`).
   * **`gpui-px` and `gpui-d3rs`:** High-level validated plots (`bar`, `line`, `scatter`, `heatmap`, `contour`, `isoline`, `boxplot`, `treemap`, `mesh_plot`) in `gpui-px`, dropping to `gpui-d3rs` only for custom scales, geometry, or GPU shaders.
   * **`gpui-design` and `gpui-themes`:** Platform-adaptive geometry, typography, control heights, and motion (`cx.design()` / `Ds::from_cx(cx)`) kept distinct from color palettes (`cx.theme()`).
   * **`gpui-builder` and `gpui-keybinding`:** Pure constraint-based responsive split/collapse solvers and conflict-checked shortcut registries.

## 2. Zoom-safe design tokens, typography, and icons { #tokens }

All spacing and text dimensions scale with user font zoom through `Rems` (`window.rem_size`), whereas corner radii, hairline borders, and shadow blurs remain crisp in `Pixels`:

* **Spacing and box insets:** In `sotf`, call `let d = Ds::from_cx(cx)` once per render method (or convert `cx.design()` metrics via `rems(px_val / 16.0)` in toolkit crates). Use 4 px grid-locked `d.inset_xs..lg` for uniform box padding (`p(...)`), `d.pad_x` / `d.pad_y` strictly on interactive controls, `d.pad_badge_x` / `d.pad_badge_y` on pills, `d.pad_panel` on panels, and `d.pad_page` on outer screens. Never call Tailwind spacing or typography helpers (`.p_4()`, `.gap_2()`, `.text_sm()`) or pass `d.pad_y` into `.p(...)` or `.px(...)`.
* **Semantic typography and tabular numerals:** Prefer `Text::eyebrow`, `Text::section_header`, `Text::body`, `Text::label`, `Text::caption`, `Text::numeric` (enabling OpenType `tnum` so live `dB`, `Hz`, `ms`, and timers never jitter horizontally), and `Heading::h1..h4`. Reserve `.text_size(d.text_xs)` for chart axis ticks and micro-readouts.
* **Buttons and icon ratios:** Render `Button` and `IconButton` directly as `RenderOnce` elements (never `.build()` or `IconButtonSize::Custom(...)`). Pair icons via `Icon::for_icon_button(name, size)` or `Icon::for_button(name, size)` so icon-to-button ratios stay inside `[0.45, 0.72]`.

```rust
let d = Ds::from_cx(cx);
let theme = cx.theme();

div()
    .p(d.pad_panel)
    .gap(d.gap_md)
    .rounded(d.r_md)
    .bg(theme.surface)
    .child(Text::section_header("Filter response"))
    .child(Text::numeric(format!("{gain_db:+.1} dB")))
    .child(
        Button::new("apply-eq", "Apply")
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Primary),
    )
```

## 3. Retained state, loop `ElementId` uniqueness, and ViewModels { #identity }

* **Unique IDs in loops and multi-instance helpers:** Every stateful control (`Button`, `IconButton`, `Select`, `Toggle`, `Slider`, `ParamSlider`, `NumberInput`, `Accordion`) and every retained Vello or canvas chart (`gpui_px::bar`, `line`, `heatmap`, `contour`) created inside a `for` loop, `.map(...)` iterator, or shared helper MUST bind a key-interpolated identifier (`.id(format!("tonal-hist-{curve_key}"))` or `Select::new( SharedString::from(format!("band-type-{idx}")) )`). Sharing one `#[track_caller]` site without `.id(...)` overwrites retained Vello state and blanks sibling charts.
* **Named accessibility disclosures:** Use `Accordion::new_named("section-id", "Section label")` (or chain `.aria_label(...)`) and ensure every interactive control exposes a non-empty accessible name (`AccessibilityBridgeSnapshot::blocking_entries()` must stay empty).
* **Pure ViewModels and shared width helpers:** Compute domain scores, loss deltas, and formatted strings in pure Rust `ViewModel` structs tested across all solver backends outside GPUI closures. Inside capped shells (`max_w(rems(72.0))`) or collapsible sidebars (`12rem` vs `3.75rem`), compute child widths through `workflow_content_width_px` and `desktop_shelf_row_layout` rather than local `const *_PX` constants.
* **Texture cleanup:** Elements uploading `RenderImage` buffers MUST call `window.drop_image` on replacement or eviction.

## 4. Mandatory verification sequence { #verification }

Run these deterministic checks before declaring any UI change complete:

1. Static token, typography, and loop-ID guard:
   ```bash
   python3 scripts/guardrails/design_token_check.py
   ```
2. Focused ViewModel and headless `LayoutOracle` geometry tests (`1000x700`, `1440x900`, `2560x1440`, `390x844`, `1.0x` and `1.5x` zoom):
   ```bash
   cargo test -p sotf-gpui --test component_tests ui_geometry_tests
   cargo test -p sotf-gpui --test screen_geometry_matrix_tests
   ```
3. Off-screen visual review and `sotf-dev-driver` PR suite (or `gpui-component-lab --conformance` when editing `gpui-toolkit`):
   ```bash
   just visual-review-check
   just dev-driver-pr
   ```

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Expansion and definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-dsp"></a>**DSP** | Digital Signal Processing. Real-time audio filtering, dynamics, spatialization, and metering algorithms. | [Section 1](#discovery) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface. Native Rust `div()` and custom-primitive UI framework maintained in `sotf-3rdparties`. | [Header](#discovery) |
| <a id="glossary-ui"></a>**UI** | User Interface. Controls, layouts, charts, and accessibility trees across desktop, plugin, mobile, and web targets. | [Header](#discovery) |
