# UI Contract: [FEATURE NAME]

* **Author:** [AUTHOR_NAME]
* **Date:** [YYYY-MM-DD]
* **Version:** 1.0
* **Spec:** [../spec.md](../spec.md)
* **Surface:** `[Screen::... | PluginType::... | UiKitComponent]`

## 1. Pure ViewModel and backend-invariance contract { #viewmodel }

| Field | Source type | Formatting and unit rule | Tabular (`tnum`) | Invariant across backends |
| :--- | :--- | :--- | :---: | :--- |
| `[FIELD_NAME]` | `[RUST_OR_SWIFT_TYPE]` | `[UNIT_AND_NONE_FALLBACK_RULE]` | Yes | `[SOLVER_OR_TRANSPORT_PARITY]` |

## 2. Five-state view matrix { #five-state-matrix }

| View state | Trigger condition | Primary content rendered | Disabled or hidden controls | Recovery action |
| :--- | :--- | :--- | :--- | :--- |
| `Empty` | No selection or empty collection | Shared `EmptyState` with icon and primary call to action | Export and Apply disabled | Focus primary picker |
| `Loading` | Background task running | Named `Progress` (`aria_label`) and cancel button | Form inputs read-only | Cancel restores prior valid state |
| `Populated` | Valid `ViewModel` snapshot | Complete charts, tables, and controls | None | Normal interaction |
| `Overflow (1.5x + Pseudo)` | `font_scale = 1.5` and `Language::Pseudo` | Single-line ellipsis or vertical stack wrap | Zero clipped buttons | Scroll container owns vertical overflow |
| `Error` | Task, device, or I/O failure | Inline `theme.error` banner with explanation | Destructive actions blocked | Retry preserves dirty user inputs |

## 3. Viewport and shell breakpoint matrix { #viewport-matrix }

| Viewport | Platform and design preset | Navigation state | Columns and layout mode | Scroll owner | Width derivation rule |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `390x844` | Phone (`AppleHig` / `Material3`) | Bottom bar | Single-column vertical stack | Screen body | `100%` viewport width |
| `1000x700` | Compact desktop | Auto-collapsed rail (`3.75rem`) | 1-2 column adaptive layout | Panel body | `workflow_content_width_px` or `desktop_shelf_row_layout` |
| `1440x900` | Standard desktop | Expanded (`12rem`) or rail | Full desktop table or grid | Panel body | `workflow_content_width_px` or `desktop_shelf_row_layout` |
| `2560x1440` | Wide desktop | Expanded (`12rem`) | Capped `72rem` workflow or even-gap shelf | Panel body | Child charts derive width from capped container |

## 4. Layout geometry and density invariants { #layout-geometry }

* **Containment:** Every visible non-scrolled child element satisfies `child.right <= container.right + 1.0`.
* **Disjointness:** Sibling controls, transport labels, and axis ticks have intersection area at most `0.5 px^2`.
* **Grid packing:** Media shelves leave trailing horizontal space strictly less than `card_width + gap`.
* **Chrome budget:** Top navigation, sub-bars, and footer consume at most `22%` of vertical height at `1440x900`.
* **Non-blank canvases:** Every rendered plot or meter region (`chart.*`, `hist.*`, `meter.*`) has non-zero pixel luminance variance.

## 5. Identity, keyboard, and accessibility contract { #identity-accessibility }

* **Tracked selectors (`dev_track`):** `[STABLE_SELECTOR_IDS]`
* **Looped widget and chart `ElementId` pattern:** `format!("<prefix>-{instance_key}")` (unique per rendered instance)
* **Keyboard focus sequence:** `Tab` / `Shift+Tab` traversal order and `Escape` dismissal target
* **Accessibility:** Every control and `Accordion` exposes a non-empty accessible label (`blocking_entries().is_empty()`), and pointer targets measure at least `24x24 px`.
