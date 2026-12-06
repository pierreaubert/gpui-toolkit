# Unreleased

# 0.11.1

## Fixed

- Implemented logarithmic bin-to-column projection (`project_spectrum_bars`)
  in `SpectrumElement` using `min_freq..max_freq` with low-frequency octave
  stretching and high-frequency max-pooling (plus linear fallback).
- Fixed negative-dBFS peak decay in `MeterData` to decay downward toward
  the noise floor and added `MeterData::new_db` and `update_with_dt`
  ballistics.
- Fixed `ScaleType::Logarithmic` tick placement in `ticks.rs` to true
  `ln(v / min) / ln(max / min)` and corrected horizontal vs. vertical
  Vello gradient orientation in `GradientMeterFillElement`.

## Performance

- Removed duplicate background quad fill in `SpectrumElement::paint_vello`,
  deferred `format_value`/`format_label` to `RenderOnce::render`, switched
  `VerticalSlider` track IDs to zero-alloc tuple `ElementId`s, and keyed
  `PotentiometerTickLinesElement` Vello cache in $O(1)$ by `Arc` pointer
  and length.

# 0.11.0

# 0.10.8

## Added

- Added a lock-free `meter_fifo` feeding spectrum `meter_data`, and reworked
  `vertical_slider` calculation and `volume_knob` internals.
- Added `spectrum_bar_gap`, `spectrum_corner_radius`, and
  `spectrum_peak_height` to `AudioDesignTokens` (mirrored to the Python
  `AudioDesignTokens` dataclass).
- Added `.design()`/`.design_tokens()` to `VolumeKnob`,
  `LevelMeterElement`, and `SpectrumElement`, plus
  `HorizontalMeterTheme::apply_design_tokens` and
  `SpectrumAxisTheme::apply_design`, so meter, knob, and spectrum
  geometry follow the platform design system.

## Fixed

- Corrected tick rendering and slider value mapping edge cases.
- The Vello meter and spectrum paint paths now honor the corner radius
  (rounded background, bottom-rounded lowest meter segment), matching
  the CPU paint output and design tokens.

## Refactored

- Reworked potentiometer knob rendering around cached tick lines/labels, a
  value arc, and a centered value display; no behavior change.

## 0.9.6 - 2026-08-23

### Performance

- Retained Vello element state for meters, spectrum, and knob controls; added allocation-contract coverage for interactive rendering paths.

# 0.9.5

## Features

- Added semantic `on_commit` handlers to potentiometers, vertical sliders, and volume knobs for drag-release and discrete keyboard/scroll changes.
- Added native delta dragging to potentiometers while preserving click-step behavior for releases without movement.

# 0.7.3

## Features

- Added `gpui-audio-kit` as the dedicated home for audio controls,
  `AudioDesignTokens`, and audio-specific control helpers.
- Moved `Potentiometer`, `VerticalSlider`, `VolumeKnob`, audio interactions,
  scale utilities, meter elements, spectrum elements, meter data, and tick
  rendering helpers into the crate.
- Added reusable horizontal meter bar rendering helpers and
  `HorizontalMeterTheme` for LUFS, width, and peak-spread style meters.
- Added reusable spectrum frequency/dB axis label and render helpers for
  analyzer-style views.
- Added `AudioToggleExt` so UI-kit `Toggle` styling can still consume audio
  design tokens without re-exporting audio APIs from UI-kit.
- Added component-lab coverage for `VerticalSlider`, `VolumeKnob`, horizontal
  meter bars, and spectrum axes.
