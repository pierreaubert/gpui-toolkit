use d3rs::scale::{LinearScale, LogScale, PowScale, Scale, SymlogScale, generate_linear_ticks};
pub use d3rs::shape::SymbolType;
use d3rs::time::{TimeFormat, TimeScale};
use std::sync::Arc;

#[cfg(feature = "gpui")]
pub use crate::annotations::ChartAnnotationShape;
#[cfg(feature = "gpui")]
pub use crate::decimation::{
    decimate_line_points_in_viewport, decimate_scatter_points_in_viewport, grid_bin_2d_indices,
};

/// Scale type for axis transformations.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum ScaleType {
    /// Linear scale (default).
    #[default]
    Linear,
    /// Logarithmic scale (base 10).
    Log,
    /// Logarithmic scale with explicit base (`base > 0 && base != 1`).
    LogBase(f64),
    /// Symmetric logarithmic scale handling zero and negative values (`sign(v) * ln(1 + |v| / constant)`).
    Symlog { constant: f64 },
    /// Power-law scale (`sign(v) * |v|^exponent`).
    Pow { exponent: f64 },
    /// Square-root scale (`sign(v) * sqrt(|v|)`).
    Sqrt,
    /// UTC time scale accepting Unix timestamps in seconds or milliseconds.
    Time,
}

impl std::hash::Hash for ScaleType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match *self {
            Self::Linear | Self::Log | Self::Sqrt | Self::Time => {}
            Self::LogBase(base) => base.to_bits().hash(state),
            Self::Symlog { constant } => constant.to_bits().hash(state),
            Self::Pow { exponent } => exponent.to_bits().hash(state),
        }
    }
}

impl ScaleType {
    /// Return true when this scale requires strictly positive domain values (`> 0`).
    #[inline]
    pub fn requires_positive(self) -> bool {
        matches!(self, Self::Log | Self::LogBase(_))
    }

    /// Forward-transform a domain value into linearised scale coordinates.
    #[inline]
    pub fn transform(self, v: f64) -> f64 {
        match self {
            Self::Linear | Self::Time => v,
            Self::Log => v.max(f64::MIN_POSITIVE).log10(),
            Self::LogBase(base) => {
                let b = if base.is_finite() && base > 0.0 && (base - 1.0).abs() > f64::EPSILON {
                    base
                } else {
                    10.0
                };
                v.max(f64::MIN_POSITIVE).log(b)
            }
            Self::Symlog { constant } => {
                let c = if constant.is_finite() && constant > 0.0 {
                    constant
                } else {
                    1.0
                };
                v.signum() * (1.0 + v.abs() / c).ln()
            }
            Self::Pow { exponent } => {
                let exp = if exponent.is_finite() && exponent != 0.0 {
                    exponent
                } else {
                    1.0
                };
                if v < 0.0 {
                    -(-v).powf(exp)
                } else {
                    v.powf(exp)
                }
            }
            Self::Sqrt => {
                if v < 0.0 {
                    -(-v).sqrt()
                } else {
                    v.sqrt()
                }
            }
        }
    }

    /// Invert a transformed coordinate back into domain space.
    #[inline]
    pub fn invert(self, t: f64) -> f64 {
        match self {
            Self::Linear | Self::Time => t,
            Self::Log => 10_f64.powf(t),
            Self::LogBase(base) => {
                let b = if base.is_finite() && base > 0.0 && (base - 1.0).abs() > f64::EPSILON {
                    base
                } else {
                    10.0
                };
                b.powf(t)
            }
            Self::Symlog { constant } => {
                let c = if constant.is_finite() && constant > 0.0 {
                    constant
                } else {
                    1.0
                };
                t.signum() * c * (t.abs().exp() - 1.0)
            }
            Self::Pow { exponent } => {
                let exp = if exponent.is_finite() && exponent != 0.0 {
                    exponent
                } else {
                    1.0
                };
                if t < 0.0 {
                    -(-t).powf(1.0 / exp)
                } else {
                    t.powf(1.0 / exp)
                }
            }
            Self::Sqrt => {
                if t < 0.0 {
                    -(t * t)
                } else {
                    t * t
                }
            }
        }
    }

    /// Format a tick value appropriately for this scale type.
    pub fn format_tick(self, v: f64) -> String {
        if !v.is_finite() {
            return String::new();
        }
        match self {
            Self::Time => format_time_value(v),
            Self::Log | Self::LogBase(_) => format_compact_tick(v),
            Self::Linear | Self::Symlog { .. } | Self::Pow { .. } | Self::Sqrt => {
                format_compact_tick(v)
            }
        }
    }
}

/// Format Unix seconds or milliseconds (`|v| >= 1e11`) via `d3rs::time::TimeFormat`.
pub(crate) fn format_time_value(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let secs = if v.abs() >= 1.0e11 {
        (v / 1000.0).round() as i64
    } else {
        v.round() as i64
    };
    if secs.rem_euclid(86_400) == 0 && secs.abs() >= 86_400 {
        TimeFormat::new("%Y-%m-%d").format(secs)
    } else if secs.abs() < 86_400 * 365 {
        TimeFormat::new("%H:%M:%S").format(secs)
    } else if secs.rem_euclid(60) == 0 {
        TimeFormat::new("%Y-%m-%d %H:%M").format(secs)
    } else {
        TimeFormat::new("%Y-%m-%d %H:%M:%S").format(secs)
    }
}

fn format_compact_tick(value: f64) -> String {
    let abs_value = value.abs();
    if abs_value < 1e-12 {
        return "0".to_string();
    }
    if abs_value >= 1_000_000.0 {
        let millions = value / 1_000_000.0;
        if (millions - millions.round()).abs() < 1e-9 {
            format!("{:.0}M", millions.round())
        } else {
            format!("{millions:.1}M")
        }
    } else if abs_value >= 1_000.0 {
        let thousands = value / 1_000.0;
        if (thousands - thousands.round()).abs() < 1e-9 {
            format!("{:.0}k", thousands.round())
        } else {
            format!("{thousands:.1}k")
        }
    } else if abs_value >= 1.0 {
        if (value - value.round()).abs() < 1e-9 {
            format!("{:.0}", value.round())
        } else {
            format!("{value:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
    } else if abs_value >= 0.01 {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    } else {
        format!("{value:.2e}")
    }
}

/// Multi-series bar layout mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarMode {
    /// Place series side-by-side within each category band (default).
    #[default]
    Grouped,
    /// Stack series cumulatively (`d3rs::shape::Stack` with `StackOffset::None`).
    Stacked,
    /// Normalize stacked series to 100% (`[0.0, 1.0]` via `StackOffset::Expand`).
    Percent,
}

/// Bar chart axis orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarOrientation {
    /// Categories along X, values along Y (default).
    #[default]
    Vertical,
    /// Categories along Y, values along X.
    Horizontal,
}

/// Multi-series area layout mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AreaMode {
    /// Independent overlapping areas sharing the baseline (default).
    #[default]
    Overlay,
    /// Cumulative stacked areas (`StackOffset::None`).
    Stacked,
    /// 100%-normalized stacked areas (`StackOffset::Expand`).
    Percent,
    /// Wiggle-minimized streamgraph (`StackOffset::Wiggle`).
    Streamgraph,
}

/// Box plot orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BoxPlotOrientation {
    /// Vertical boxes along X bins (default).
    #[default]
    Vertical,
    /// Horizontal boxes along Y bins.
    Horizontal,
}

impl From<BarOrientation> for BoxPlotOrientation {
    fn from(value: BarOrientation) -> Self {
        match value {
            BarOrientation::Vertical => Self::Vertical,
            BarOrientation::Horizontal => Self::Horizontal,
        }
    }
}

/// Shared custom tick formatter supporting both `d3-format` specifier strings and closures.
#[derive(Clone)]
pub struct TickFormatter(pub Arc<dyn Fn(f64) -> String + Send + Sync>);

impl std::fmt::Debug for TickFormatter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TickFormatter(..)")
    }
}

impl TickFormatter {
    #[inline]
    pub fn format(&self, value: f64) -> String {
        (self.0)(value)
    }
}

/// Conversion trait accepting either a `d3-format` specifier (`".2f"`, `".2s"`, `"%"`)
/// or a closure `Fn(f64) -> String`.
pub trait IntoTickFormatter {
    fn into_tick_formatter(self) -> TickFormatter;
}

impl IntoTickFormatter for TickFormatter {
    fn into_tick_formatter(self) -> TickFormatter {
        self
    }
}

impl IntoTickFormatter for &str {
    fn into_tick_formatter(self) -> TickFormatter {
        let spec = d3rs::format::parse_specifier(self);
        TickFormatter(Arc::new(move |value| {
            d3rs::format::DEFAULT_LOCALE.format(&spec, value)
        }))
    }
}

impl IntoTickFormatter for String {
    fn into_tick_formatter(self) -> TickFormatter {
        let spec = d3rs::format::parse_specifier(&self);
        TickFormatter(Arc::new(move |value| {
            d3rs::format::DEFAULT_LOCALE.format(&spec, value)
        }))
    }
}

impl<F> IntoTickFormatter for F
where
    F: Fn(f64) -> String + Send + Sync + 'static,
{
    fn into_tick_formatter(self) -> TickFormatter {
        TickFormatter(Arc::new(self))
    }
}

/// Stack-allocated unified continuous scale implementing `d3rs::scale::Scale<f64, f64>`
/// across all [`ScaleType`] variants.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PxScale {
    Linear(LinearScale),
    Log(LogScale),
    Symlog(SymlogScale),
    Pow(PowScale),
    Time {
        domain_min: f64,
        domain_max: f64,
        range_min: f64,
        range_max: f64,
    },
}

impl PxScale {
    pub(crate) fn new(
        scale_type: ScaleType,
        domain_min: f64,
        domain_max: f64,
        range_min: f64,
        range_max: f64,
    ) -> Self {
        match scale_type {
            ScaleType::Linear => Self::Linear(
                LinearScale::new()
                    .domain(domain_min, domain_max)
                    .range(range_min, range_max),
            ),
            ScaleType::Log => {
                let d0 = domain_min.max(1e-10);
                let d1 = domain_max.max(d0 * 1.000_001);
                Self::Log(LogScale::new().domain(d0, d1).range(range_min, range_max))
            }
            ScaleType::LogBase(base) => {
                let b = if base.is_finite() && base > 0.0 && (base - 1.0).abs() > f64::EPSILON {
                    base
                } else {
                    10.0
                };
                let d0 = domain_min.max(1e-10);
                let d1 = domain_max.max(d0 * 1.000_001);
                Self::Log(
                    LogScale::new()
                        .base(b)
                        .domain(d0, d1)
                        .range(range_min, range_max),
                )
            }
            ScaleType::Symlog { constant } => {
                let c = if constant.is_finite() && constant > 0.0 {
                    constant
                } else {
                    1.0
                };
                Self::Symlog(
                    SymlogScale::new()
                        .constant(c)
                        .domain(domain_min, domain_max)
                        .range(range_min, range_max),
                )
            }
            ScaleType::Pow { exponent } => {
                let exp = if exponent.is_finite() && exponent != 0.0 {
                    exponent
                } else {
                    1.0
                };
                Self::Pow(
                    PowScale::new()
                        .exponent(exp)
                        .domain(domain_min, domain_max)
                        .range(range_min, range_max),
                )
            }
            ScaleType::Sqrt => Self::Pow(
                PowScale::new()
                    .exponent(0.5)
                    .domain(domain_min, domain_max)
                    .range(range_min, range_max),
            ),
            ScaleType::Time => Self::Time {
                domain_min,
                domain_max,
                range_min,
                range_max,
            },
        }
    }
}

impl Scale<f64, f64> for PxScale {
    fn scale(&self, value: f64) -> f64 {
        match self {
            Self::Linear(s) => s.scale(value),
            Self::Log(s) => s.scale(value),
            Self::Symlog(s) => s.scale(value),
            Self::Pow(s) => s.scale(value),
            Self::Time {
                domain_min,
                domain_max,
                range_min,
                range_max,
            } => {
                let span = domain_max - domain_min;
                if span.abs() <= f64::EPSILON {
                    f64::midpoint(*range_min, *range_max)
                } else {
                    let t = (value - domain_min) / span;
                    range_min + (range_max - range_min) * t
                }
            }
        }
    }

    fn invert(&self, value: f64) -> Option<f64> {
        match self {
            Self::Linear(s) => s.invert(value),
            Self::Log(s) => s.invert(value),
            Self::Symlog(s) => s.invert(value),
            Self::Pow(s) => s.invert(value),
            Self::Time {
                domain_min,
                domain_max,
                range_min,
                range_max,
            } => {
                let span = range_max - range_min;
                if span.abs() <= f64::EPSILON {
                    None
                } else {
                    let t = (value - range_min) / span;
                    Some(domain_min + (domain_max - domain_min) * t)
                }
            }
        }
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        match self {
            Self::Linear(s) => s.ticks(count),
            Self::Log(s) => s.ticks(count),
            Self::Symlog(s) => s.ticks(count),
            Self::Pow(s) => s.ticks(count),
            Self::Time {
                domain_min,
                domain_max,
                ..
            } => {
                if count == 0 {
                    return Vec::new();
                }
                let is_millis = domain_min.abs().max(domain_max.abs()) >= 1.0e11;
                let factor = if is_millis { 1000.0 } else { 1.0 };
                let sec_min = (domain_min / factor).floor() as i64;
                let sec_max = (domain_max / factor).ceil() as i64;
                if (sec_max - sec_min).abs() < 2 {
                    return generate_linear_ticks(*domain_min, *domain_max, count);
                }
                let ts = TimeScale::new().domain(sec_min, sec_max);
                let lo = domain_min.min(*domain_max);
                let hi = domain_min.max(*domain_max);
                let ticks: Vec<f64> = ts
                    .time_ticks(count)
                    .into_iter()
                    .map(|t| (t as f64) * factor)
                    .filter(|&v| v >= lo && v <= hi)
                    .collect();
                if ticks.is_empty() {
                    generate_linear_ticks(*domain_min, *domain_max, count)
                } else {
                    ticks
                }
            }
        }
    }

    fn domain(&self) -> (f64, f64) {
        match self {
            Self::Linear(s) => s.domain(),
            Self::Log(s) => s.domain(),
            Self::Symlog(s) => s.domain(),
            Self::Pow(s) => s.domain(),
            Self::Time {
                domain_min,
                domain_max,
                ..
            } => (*domain_min, *domain_max),
        }
    }

    fn range(&self) -> (f64, f64) {
        match self {
            Self::Linear(s) => s.range(),
            Self::Log(s) => s.range(),
            Self::Symlog(s) => s.range(),
            Self::Pow(s) => s.range(),
            Self::Time {
                range_min,
                range_max,
                ..
            } => (*range_min, *range_max),
        }
    }
}
