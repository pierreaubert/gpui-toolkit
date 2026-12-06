# Unreleased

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
