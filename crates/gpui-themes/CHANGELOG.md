# Unreleased

# 0.12.1

## Added

- Added `EditorTheme::to_icon_button_theme()` so theme-managed views can style
  `IconButton` controls against the active `EditorTheme` without global
  `ThemeState`.

## Changed

- Replaced raw `px(...)` layout and swatch sizes in `ThemeEditor`,
  `ComponentShowcase`, and `theme_showcase` with rem-based and `DesignSystem`
  sizing.
- Migrated `ThemeEditor`, `ComponentShowcase`, and `theme_showcase` buttons
  from `.build()` to `RenderOnce` `Button` (`ButtonSize::Sm` / `ButtonSize::Md`)
  and `IconButton` (`IconButtonSize::Sm`) so theme previews honor active
  `DesignSystem::control_heights`.

# 0.11.1

## Fixed

- Updated sRGB linearization threshold to `0.04045`, composited translucent
  foregrounds over background before computing `contrast_ratio`, updated
  `EditorTheme::appearance()` luminance threshold to `0.1791`, and solved
  `text_primary` jointly against both `background` and `surface` in
  `auto_fix_contrast`.

## Performance

- Replaced the 1%-step loop in `nearest_passing_color` with a 24-step
  `f32::midpoint` binary search and cached `cached_accessibility_badge`
  on `ThemeEditor` across redraws.

# 0.11.0

# 0.10.8 - 2026-10-09

## Added

- Added `token_export` (CSS-variable/Style-Dictionary round-trip with
  `gpui-design`) and `contrast_fix` (nearest passing WCAG color + editor
  badge).
- Theme mode preference now live-resolves OS dark mode, and transitions
  honor the reduced-motion gate.
- Added empty `gpu-2d`/`gpu-3d` feature flags for workspace feature
  unification.
- Checked `text_primary/background` before `text_on_accent/accent` in
  `accessibility_issues` so the most common failure reports first.

# 0.9.6 - 2026-08-23

## Fixed

- Restored child notification propagation for edited and built-in theme state.

# 0.7.4

## Maintenance

- Version bump; no user-facing changes.

# 0.6.2

## New

- Added a markdown editor as a demo for gpui-toolkit
- Started to migrate to new design/builder pattern
- Added a long list of new components wave 1

## Changes

- Feat(elisp): 100% subr.el compatibility (494/494 forms)
- Started the fully automated UI generation for plugins
- Manual review of sotf engine: found a lot of small bugs esp. on latency management
- Made the themes uniform
- Splitted autoeq UI from the the UI Kit
- Move crates around to match what is on crates.io and make it easier to update
