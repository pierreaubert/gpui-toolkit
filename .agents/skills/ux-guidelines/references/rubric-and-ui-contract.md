# Five-point UX review rubric and UI contract reference

* **Author:** Pierre F. Aubert
* **Date:** 2026-12-31
* **Version:** 2.0

Use this deterministic rubric when auditing screenshots from `plugin_visual_review` or `gpui-component-lab` and when authoring `contracts/ui-contract.md` in Spec-Kit.

## 1. Five-point screenshot and layout rubric { #rubric }

Evaluate seeded captures (realistic populated albums, active queues, multi-band EQ curves, and non-trivial plugin chains, never empty-only placeholders) at `390x844`, `1000x700`, `1440x900`, and `2560x1440`:

1. **Dead space and container nesting:** Confirm zero double-padded bordered cards inside cards, trailing horizontal shelf waste strictly below `card_width + gap`, and child charts sized to their immediate capped container rather than raw window width.
2. **Chrome-to-content budget:** Measure vertical pixels consumed by title bars, sub-tabs, steppers, and transport footers. Actionable content (tracks, curves, meters, parameters) must own at least `78%` of vertical height at `1440x900`.
3. **Squint-test visual hierarchy:** Blur the capture slightly and verify one unmistakable focal anchor per screen (the response curve, the track table, or the active wizard step), with secondary labels one step smaller (`Text::label` or `Text::caption`) and muted (`theme.text_secondary` / `theme.text_muted`).
4. **Column alignment and numeral stability:** Verify left edges of headings, labels, cards, and tables snap to shared vertical guide lines across full and partial rows, and confirm every numeric column or live meter enables tabular numerals (`Text::numeric` / `tnum`).
5. **Zero-clipping, zero-overlap, and complete keyboard/ARIA reachability:** Verify `LayoutOracle` reports zero `HorizontalOverflow`, `SiblingOverlap`, `BlankCanvasRegion`, `DuplicateSelector`, or `UnnamedAccessibleNode` findings at both `1.0x` and `1.5x` (`Language::Pseudo`) font scale.

## 2. Mandatory five-state view matrix checklist { #five-states }

Every `contracts/ui-contract.md` must specify concrete behavior for all five states:

| State | Mandatory UX behavior | Automated assertion |
| :--- | :--- | :--- |
| `Empty` | Shared `EmptyState` with semantic icon, one-sentence explanation, and single primary call-to-action button | `assert_visible` on primary CTA, export/apply disabled |
| `Loading` | Named `Progress` or `Spinner` (`aria_label` set), responsive cancel control, zero frozen UI thread | `AccessibilityTree` has zero unnamed progress nodes |
| `Populated` | Realistic multi-item fixture rendered with finite units, distinct chart IDs, and non-zero plot variance | `ViewModel` unit tests across all backends + `LayoutOracle` |
| `Overflow (1.5x + Pseudo)` | `font_scale = 1.5` and `Language::Pseudo` wrap or ellipsize without button clipping or label collision | `LayoutOracle` zero overflow/overlap at `1000x700` |
| `Error` | Inline `theme.error` banner stating what failed and how to recover while keeping user inputs intact | `.scn` fault-injection retry scenario passes |

## 3. Global token vs per-screen triage order { #triage-order }

When multiple surfaces feel sparse or inconsistent, fix defects in top-down leverage order:

1. **P0 (Global tokens and shell):** Typography scale, `Ds` insets/gaps, `DesignSystem::control_heights`, sidebar collapse thresholds, and transport footer proportions.
2. **P1 (Shared component and chart primitives):** `gpui-ui-kit` controls, `gpui-px` axis/legend margins and auto-scaled tick density, `plugins-gpui` headers and section styles.
3. **P2 (Individual screens and bespoke plugin editors):** Per-screen `ViewModel` projections, responsive column breakpoints, and vintage `Analog*` skins.

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Expansion and definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications. Role, state, and accessible-name contract verified through `AccessibilityTree`. | [Section 1](#rubric) |
| <a id="glossary-cta"></a>**CTA** | Call to Action. Primary button initiating the main user task in an empty or wizard view. | [Section 2](#five-states) |
| <a id="glossary-eq"></a>**EQ** | Equalization. Parametric or linear-phase frequency-response filtering. | [Section 1](#rubric) |
