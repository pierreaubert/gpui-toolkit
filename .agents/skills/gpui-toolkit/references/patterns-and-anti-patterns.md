# GPUI Toolkit patterns and anti-patterns reference

* **Author:** Pierre F. Aubert
* **Date:** 2026-12-31
* **Version:** 2.0

Concrete side-by-side patterns replacing legacy snippets that caused token drift, broken zoom scaling, blank charts, or runtime duplicate-ID panics across `gpui-toolkit` and `all_of_sotf`.

## 1. Replacement table for common anti-patterns { #replacements }

| Legacy anti-pattern (do not write) | Verified pattern (always write) | Defect prevented |
| :--- | :--- | :--- |
| `div().p_4().gap_2().text_sm()` | `div().p(d.inset_lg).gap(d.gap).child(Text::label(s))` | Tailwind bypass that ignores platform `DesignSystem` rules |
| `div().p(px(ds.spacing.card_padding))` | `div().p(d.pad_panel)` or `div().p(rems(ds.spacing.card_padding / 16.0))` | Frozen pixel padding when user invokes font zoom (`1.25x`, `1.5x`) |
| `div().px(d.pad_y)` or `div().p(d.pad_x)` | `div().p(d.inset_sm)` or `div().px(d.pad_x).py(d.pad_y)` | Off-grid 5 px horizontal box padding on macOS preset |
| `Text::new(x).size(TextSize::Xs).muted(true)` | `Text::caption(x)` | Drift when semantic role styling updates in `gpui-ui-kit` |
| `Text::new(format!("{db:.1} dB"))` | `Text::numeric(format!("{db:.1} dB"))` | Horizontal readout jitter on live meters and timers |
| `Button::new("id", "Go").build()` | `Button::new("id", "Go")` (via `RenderOnce`) | Skips `DesignSystem::control_heights` and `AriaState` registration |
| `IconButton::with_child("x", Icon::new(IconName::X))` | `IconButton::with_child("x", Icon::for_icon_button(IconName::X, IconButtonSize::Sm)).size(IconButtonSize::Sm)` | Out-of-ratio icon size outside `[0.45, 0.72]` |
| `ButtonSet` with `"Off"` / `"On"` options | `Toggle::new("bypass", is_enabled)` | Selected `"Off"` highlighted in accent color so disabled looks active |
| `Accordion::new()` without accessible name | `Accordion::new_named("detector-acc", "Detector")` | Unnamed `AccessibilityTree` node blocking screen readers and visual QA |
| `for c in curves { root.child(bar(&x, &c.y)) }` | `for c in curves { root.child(bar(&x, &c.y).id(format!("hist-{}", c.key))) }` | `#[track_caller]` Vello collision leaving `N - 1` charts blank |
| `for b in bands { Select::new("band-kind") }` | `for (i, b) in bands.iter().enumerate() { Select::new(SharedString::from(format!("band-kind-{i}"))) }` | Duplicate GPUI `ElementId` panic across multi-band or Analog editors |
| `const RESERVE_PX: f32 = 192.0` in screen module | `desktop_shelf_row_layout(...)` or `workflow_content_width_px(...)` | Clipping at `2560x1440` (`72rem` cap) or right-margin waste on collapsed rail |

## 2. Audio and plugin UI toolkit guide { #audio-plugins }

* **Parameter controls:** Use `ParamSlider` for bounded continuous parameters with unit readouts, `Slider::bipolar` for zero-centered gain/pan/tilt controls, `Potentiometer` or `VolumeKnob` for rotary controls (including vintage `AnalogEq`, `AnalogCompressor`, and `AnalogLimiter` views), and `VuMeter` (normalizing `-0.0` to `0.0`) for analog level displays.
* **Theme inheritance:** Built-in plugin views inherit the user's active theme accent through `plugin_theme.rs` and `PluginViewTheme`, keeping WCAG AA contrast (`>= 4.5:1`). Do not hardcode amber hex values or alarm-red category headers.
* **Declarative `PluginLayout` invariants (`sotf-daw`):** Every parameter in `P::PARAMS` must appear in `P::LAYOUT`, at most one enabled interactive control may bind a parameter per viewport, and at least one `main` group must declare `GroupOverflow::KeepVisible` with `collapse_priority == 1.0` (`cargo test -p sotf-plugins --test layout_invariants --test param_parity_tests`).

## 3. Adding or modifying shared `gpui-ui-kit` components { #adding-components }

1. Keep `#![forbid(unsafe_code)]` intact across portable toolkit crates.
2. Derive `Clone, Copy, Debug, Default, PartialEq, Eq` on size and variant enums, and expose builder methods returning `Self`.
3. Read colors from `cx.theme()`, geometry/heights from `cx.design()`, and register ARIA metadata (`aria_role`, `aria_label`, `AriaState`) through `cx.register_accessible(...)`.
4. Update all locale tables in `crates/gpui-ui-kit/src/i18n.rs` whenever user-facing toolkit strings change.
5. Add unit tests under `crates/gpui-ui-kit/tests/components/`, register a `gpui-component-lab` story covering `default`, `focused`, `disabled`, `selected`, `narrow`, and `high_contrast` states, and run `just qa-gpui-conformance` in `/Volumes/home_tmp/src/gpui-toolkit`.

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Expansion and definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications. Semantic role, state, and label metadata exposed through `gpui-ui-kit::accessibility`. | [Section 3](#adding-components) |
| <a id="glossary-wcag"></a>**WCAG** | Web Content Accessibility Guidelines. Contrast (`>= 4.5:1`) and pointer target size (`>= 24x24 px`) standards. | [Section 2](#audio-plugins) |
