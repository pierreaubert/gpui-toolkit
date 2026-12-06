# Unreleased

# 0.11.2

## Fixed

- Replaced two-pass fractional/flex scaling in `distribute_remaining` with
  an iterative CSS-Flexbox-style freeze loop (`FreezeMask` inline `u64`
  bitset) so clamped min/max constraints redistribute remaining space
  accurately across all siblings.

## Performance

- Replaced `HashMap::keys().next()` eviction in `TextMeasureCache` with a
  deterministic Second-Chance FIFO `ClockMap`.

# 0.11.1

## Added

- `TextMeasureCache` enforces a 4 MiB charged-byte budget across
  retained prepared texts and computed sizes (previously count caps
  only, so one huge text could pin unbounded memory), with
  `stats()` counters (retained/high-water bytes, evictions) and a
  `trim()` memory-pressure hook.

# 0.11.0

# 0.10.11

## Added

- Split the solver pass (`solve`) for readability and added `child_info`
  unit tests covering priority collapse.
- Added empty `gpu-2d`/`gpu-3d` feature flags for workspace feature
  unification.

## Fixed

- Split the layout-showcase render path so large scenes stay responsive.

## 0.9.9 - 2026-08-23

### Performance

- Added stable text-measure cache keys so repeated solver passes can reuse measured text safely.

## Performance

- Added `RetainedLayoutSolver`, a stateful convenience API that reuses the
  flat solved-tree arena, child-index buffers, and text cache across frame-rate
  layout passes.

## Safety

- Removed lifetime transmutation from reusable solver scratch storage by
  retaining child indices instead of borrowed layout-node references.
- Replaced the self-referential `LayoutState` preference cache with safe,
  snapshot-owned lookup maps.
- `LayoutPreferenceSnapshot` is no longer `Copy`; clone it explicitly when a
  second owned snapshot value is needed.

## QA

- Added non-vacuous property tests for recursive/flat solver parity and
  feasible flexible-layout allocation bounds.
- Added native desktop UI smoke mode for maintained Linux, macOS, and Windows
  CI jobs.

# 0.7.4

## Demos

- Layout showcase now starts directly on the platform GPUI backends and installs
  the theme and design-system globals without depending on `gpui-miniapp`.
- Removed the showcase dependency on `gpui-ui-kit`, breaking the builder/UI-kit
  crate cycle so `gpui-ui-kit` can depend on `gpui-builder`.

## Visual regression

- Visual regression manifests are now serializable for screenshot runners.
- Added required color-scheme coverage validation and deterministic output
  paths for capture artifacts.

## Performance

- `SolvedNode`, `LayoutDebugReport`, and `LayoutDebugWarning` now borrow IDs,
  labels, and display-tier strings from the source layout tree instead of
  cloning them, cutting allocation overhead in solved-layout reporting.

# 0.6.3

## Accessibility tree model

- New `accessibility` module with a pure accessibility representation for solved layouts:
  `AccessibilityTree`, `AccessibilityNode`, `AccessibilityRole`, and `AccessibilityMetadata`.
- Added `accessibility_tree_from_solved(&SolvedNode, metadata)` to derive a hierarchical
  accessibility view from solver output while preserving visibility/collapse semantics.
- Added default role mapping for container/slot/collapsed-tab cases, with optional
  per-node overrides for role, label, and description.
- Re-exported the accessibility API from `lib.rs`.

# 0.6.2

## Plugin chassis layout primitives

- New `plugin_chassis` module: owned, platform-agnostic descriptors for
  audio plugin chassis layouts — `ChassisLayout`, `HeaderSpec`,
  `SectionSpec`, `RowSpec` (`KnobRow` / `BandToggle` / `ReadoutTile` /
  `ToggleGroup`), `KnobSlot`, optional `FooterSpec`. Stays free of GPUI
  dependencies per the crate's contract; renderers consume the
  descriptors directly.
- `ChassisLayout::solve(available_width)` returns `SolvedChassis` —
  per-section width + visibility — using a small purpose-built priority
  collapse algorithm (lowest priority drops first; ties drop the later
  index first; sections with `priority >= 1.0` are never dropped, even
  when the available width is below their `min_width`). Avoids the
  arena gymnastics of building a nested `LayoutNode` tree for what is a
  one-axis flex with collapse.
- 11 new tests covering wide / narrow / tie-break / never-collapse /
  empty-chassis / total-width-fits cases.
- Re-exported `ChassisLayout`, `HeaderSpec`, `FooterSpec`, `SectionSpec`,
  `RowSpec`, `KnobSlot`, `SolvedChassis`, `SolvedSection` from `lib.rs`.

# 0.6.1

## New

- Started to migrate to new design/builder pattern
- Added gpui-builder in app-gpui
- Started the migration to the new gpui-builder
