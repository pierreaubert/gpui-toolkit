/// Label and normalized position for a spectrum axis tick.
#[derive(Clone, Debug, PartialEq)]
pub struct SpectrumAxisLabel {
    pub label: String,
    pub position: f32,
}

/// Label and normalized position for a fixed dB axis tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectrumDbAxisLabel {
    pub label: &'static str,
    pub position: f32,
}

pub(super) const SPECTRUM_DB_AXIS_LABELS: [SpectrumDbAxisLabel; 4] = [
    SpectrumDbAxisLabel {
        label: "0",
        position: 0.029,
    },
    SpectrumDbAxisLabel {
        label: "-20",
        position: 0.223,
    },
    SpectrumDbAxisLabel {
        label: "-40",
        position: 0.417,
    },
    SpectrumDbAxisLabel {
        label: "-60",
        position: 0.612,
    },
];

/// Zoom-safe dB axis labels replacing the 0 dB tick with the +3 dB headroom
/// ceiling so "+3" and "0" cannot collide under accessible text scaling.
pub(super) const SPECTRUM_ZOOM_SAFE_DB_AXIS_LABELS: [SpectrumDbAxisLabel; 4] = [
    SpectrumDbAxisLabel {
        label: "+3",
        position: 0.0,
    },
    SpectrumDbAxisLabel {
        label: "-20",
        position: 0.223,
    },
    SpectrumDbAxisLabel {
        label: "-40",
        position: 0.417,
    },
    SpectrumDbAxisLabel {
        label: "-60",
        position: 0.612,
    },
];
