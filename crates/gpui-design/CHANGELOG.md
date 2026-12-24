# Unreleased

# 0.12.2

## Changed

- Normalized `grid_unit` to `4.0` on `DesignSystem::macos()` and
  `DesignSystem::apple_hig()` and tightened default `card_padding` /
  `section_gap` (`12 / 14 px` on macOS, `16 / 20 px` on Apple HIG) so micro-grid
  spacing and button icon gaps do not silently double on Apple platforms.
- Expanded `DensityTier::scale()` from `0.9 / 1.0 / 1.1` to `0.75 / 1.0 / 1.2`
  so `Compact`, `Medium`, and `Expanded` tiers produce a meaningful layout
  density difference.

## Added

- Added `SpacingRules::scaled_{control_padding_x,control_padding_y,control_gap,section_gap,card_padding}()`
  helpers applying the active `DensityTier` scale consistently.
- Added monotonic step helpers `TypographyRules::{xs,sm,md,lg,xl,xxl}_size()`
  derived from `small_size`, `base_size`, and `large_size`.

# 0.12.1

## Added

- Added `ControlHeights { xs, sm, md, lg, xl }` (`24 / 28 / 34 / 40 / 48`
  logical px defaults at a `16 px` rem baseline) with a validated
  `ControlHeights::new(...)` constructor (`0 < xs <= sm <= md <= lg <= xl`).
- Added `#[serde(default)] pub control_heights: ControlHeights` to
  `DesignSystem` across all 8 presets (`Neutral`, `Macos`, `AppleHig`,
  `Material3`, `Fluent`, `Adwaita`, `Breeze`, `Carbon`), exported
  `control.height.{xs,sm,md,lg,xl}` in Style Dictionary / CSS / Tailwind
  token outputs (`STYLE_DICTIONARY_TOKEN_COUNT = 65`), and wired conformance
  validation for control height tiers.

# 0.11.1

## Performance

- Added zero-allocation `visit_style_dictionary_tokens` and
  `style_dictionary_token_count()` used by `conformance_report` so
  verifying the 60-token count avoids allocating temporary `DesignToken`
  vectors and strings.

# 0.11.0

# 0.10.7

## Added

- Added `DensityTier` with density/RTL-aware spacing fields, fluid type
  ramps, Material 3 opacities, and CSS/Tailwind token emitters.
- Added `DesignLanguage::from_id` with an `apple` alias for the Apple
  HIG design language (unknown ids fall back to the platform default).

## Refactored

- Normalized formatting in the design-system token export; no behavior
  change.

# 0.7.3

## New

- Added `DesignConformanceMatrix` for CI-facing validation across every
  built-in preset in standard and reduced-motion modes.
- Added serializable all-preset token export with stable dot-name fields for
  Style Dictionary / design-tool pipelines.

# 0.6.0

## New

- Started to migrate to new design/builder pattern
