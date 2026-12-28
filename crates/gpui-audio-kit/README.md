# gpui-audio-kit

Audio-focused GPUI controls and visualizations for `gpui-toolkit`.

## Public Surface

- `Potentiometer`, `VerticalSlider`, `VolumeKnob`
- `AudioDesignTokens`, `AudioScale`, and audio interaction helpers
- `audio_automation_pattern_report()` for release-ready automation-control
  patterns covering gain, frequency, fader, monitor volume, and meter feedback
- `audio_visual_regression_manifest()` for CI-ready audio control screenshot
  coverage across component-lab story ids, viewports, and color schemes
- `LevelMeterElement`, `MeterColors`, `HorizontalMeterTheme`,
  `render_horizontal_meter_bar`, `render_horizontal_meter_bar_with`, and
  `horizontal_meter_accessibility_summary`
- `SpectrumElement`, `SpectrumColors`, `MeterData`, `SpectrumAxisTheme`,
  `spectrum_frequency_axis_labels`, `spectrum_db_axis_labels`,
  `render_spectrum_frequency_axis`, and `render_spectrum_db_axis`
- `TickConfig`, `TickMark`, `ScaleType`, and `render_tick_row`
- `AudioToggleExt` for applying audio design tokens to `gpui_ui_kit::Toggle`
- `AuralizationDeck`, `AuralizationSlot`, `AuralizationError`,
  `GardnerConvolver`, `HammersteinConfig`, `StereoImpulseSpec`,
  `measure_lufs_i`, and `lufs_match_gain` for real-time stereo/binaural
  loudness-matched auralization auditioning

`gpui-ui-kit` intentionally does not re-export these APIs.

## Accessibility Metadata

Interactive audio controls register ARIA-style metadata during render and also
expose non-rendering summaries for hosts, tests, and future native accessibility
bridges. `AudioAccessibilitySummary` captures the control type, label, ARIA
role, value/range text, normalized position, state flags, peak values, and a
screen-reader-friendly description.

```rust
use gpui_audio_kit::{Potentiometer, AudioScale};

let summary = Potentiometer::new("freq")
    .label("Frequency")
    .value(1000.0)
    .min(20.0)
    .max(20_000.0)
    .unit("Hz")
    .scale(AudioScale::Logarithmic)
    .accessibility_summary();

assert_eq!(summary.control_type, "potentiometer");
assert_eq!(summary.value_text.as_deref(), Some("1000 Hz"));
```

## Automation Patterns

`audio_automation_pattern_report()` is a non-rendering release artifact for
plugin and playback control automation. It records stable patterns for
continuous gain/mix controls, logarithmic frequency controls, vertical channel
faders, monitor-volume mute controls, and read-only meter feedback. Each row
names the recommended control, scale, expected interactions, accessibility
summary contract, and release evidence.

```rust
use gpui_audio_kit::audio_automation_pattern_report;

let report = audio_automation_pattern_report();
assert!(report.blocking_entries().is_empty());
assert!(report.pattern("log-frequency").is_some());
```

## Visual Regression Manifest

`audio_visual_regression_manifest()` is a stable capture inventory for audio UI
release QA. It expands the renderer-backed component-lab audio stories across
desktop-panel and compact-strip viewports plus light, dark, and high-contrast
color schemes. Each capture records deterministic baseline, actual, and diff
artifact paths under `artifacts/gpui-audio-kit/visual/`.

```rust
use gpui_audio_kit::audio_visual_regression_manifest;

let manifest = audio_visual_regression_manifest();
assert_eq!(manifest.capture_count(), manifest.expected_capture_count());
assert!(manifest.validate_unique_capture_ids());
```

## Component Lab Coverage

`gpui-component-lab` includes renderer-backed stories for `Potentiometer`,
`VerticalSlider`, `VolumeKnob`, level meters, horizontal meter bars, spectrum
elements, and reusable spectrum axes. The visual regression manifest uses the
same story ids so screenshot runners can capture and diff those surfaces without
duplicating the audio-kit coverage list.
## 2D renderer selection

Spectrum, meters, potentiometers, and volume knobs use Vello by default when the crate's `vello` feature is enabled. Their builders expose `renderer_2d` and `vello_backend` so automated QA can force Vello CPU/WGPU or the Legacy painter. `VelloBackend::Auto` falls back safely when a custom WGPU draw is unavailable; disabling the feature preserves the Legacy implementation.

## Auralization

`gpui_audio_kit::auralization` provides a real-time stereo and binaural
loudness-matched audition engine (`Dry` / `SlotA` / `SlotB` / `Measured`) built
around non-uniform partitioned convolution:

- `AuralizationDeck`: 4-slot audition engine with 10 ms equal-power Hann
  crossfading and optional ITU-R BS.1770 LUFS matching across slots.
- `GardnerConvolver`: non-uniform Gardner partitioned convolver (`64`-sample
  base hop latency, zero heap allocations in `process_block`) for long room and
  loudspeaker impulse responses.
- `StereoImpulseSpec`: stereo/binaural impulse bundle supporting off-axis
  blending, `.sofa` HRIR convolution, `SSIR` room tails, and nonlinear synthesis.
- `HammersteinConfig`: 2nd- and 3rd-harmonic nonlinear loudspeaker distortion
  parameters (`h2_coeff`, `h3_coeff`).
- `measure_lufs_i` & `lufs_match_gain`: ITU-R BS.1770 / EBU R128 K-weighted
  integrated loudness measurement and bounded (`±20 dB`) makeup-gain helper.

```rust
use gpui_audio_kit::{
    AuralizationDeck, AuralizationSlot, GardnerConvolver, HammersteinConfig,
    StereoImpulseSpec, lufs_match_gain, measure_lufs_i,
};

let sr = 48_000;
let dry = vec![0.2_f32; 4_800];
let target_lufs = measure_lufs_i(&dry, &dry, sr);

let mut spec = StereoImpulseSpec::from_mono_ir("Candidate A", sr, vec![0.5, 0.1])?;
spec.hammerstein = HammersteinConfig {
    enabled: true,
    h2_coeff: 0.02,
    h3_coeff: -0.01,
};

let mut deck = AuralizationDeck::new(sr, dry.clone(), dry)?;
deck.load_slot(AuralizationSlot::SlotA, spec)?;
deck.select_slot(AuralizationSlot::SlotA);

let gain = lufs_match_gain(-18.0, target_lufs);
let mut conv = GardnerConvolver::new(&[0.8, 0.2]);
let mut out = [0.0_f32; 64];
conv.process_block(&[0.0_f32; 64], &mut out);
assert!(gain > 0.0);
# Ok::<(), gpui_audio_kit::AuralizationError>(())
```
