//! Scale module for mapping data domains to visual ranges
//!
//! Scales are the foundation of data visualization, providing functions to map
//! abstract data values to visual representations.
//!
//! ## Continuous Scales
//!
//! - [`LinearScale`]: Map continuous numeric domain to continuous range
//! - [`LogScale`]: Logarithmic mapping for exponential data
//! - [`PowScale`]: Power/exponential mapping (includes sqrt)
//! - [`SymlogScale`]: Symmetric log that handles negative values and zero
//!
//! ## Sequential and Diverging Color Scales
//!
//! - [`SequentialScale`]: Map continuous domain to colors via an interpolator
//! - [`DivergingScale`]: Map a three-point domain to colors, midpoint pinned
//! - [`SequentialLogScale`]: Sequential scale with logarithmic normalization
//! - [`SequentialPowScale`]: Sequential scale with power normalization
//! - [`SequentialSymlogScale`]: Sequential scale with symmetric-log normalization
//!
//! ## Quantizing Scales
//!
//! - [`QuantizeScale`]: Map continuous domain to discrete range (uniform segments)
//! - [`QuantileScale`]: Map sampled domain to discrete range (equal-count segments)
//! - [`ThresholdScale`]: Map continuous domain to discrete range (explicit thresholds)
//!
//! ## Categorical Scales
//!
//! - [`OrdinalScale`]: Map discrete domain values to discrete range values
//! - [`BandScale`]: Divide range into bands for categorical data (bar charts)
//! - [`PointScale`]: Position categorical data at points (scatter plots)

/// `f64::clamp` that never panics: `clamp` asserts `min <= max` and
/// non-NaN bounds, but scale domains can be NaN (e.g. extent of an
/// all-NaN field). Non-finite bounds mean "do not clamp" — the value
/// flows through and downstream arithmetic yields NaN, which
/// renderers already skip.
pub(crate) fn clamp_to_finite_bounds(value: f64, a: f64, b: f64) -> f64 {
    let lo = a.min(b);
    let hi = a.max(b);
    if lo.is_finite() && hi.is_finite() {
        value.clamp(lo, hi)
    } else {
        value
    }
}

mod extra;
mod linear;
mod log;
mod ordinal;
mod pow;
mod quantile;
mod quantize;
mod sequential;
mod symlog;
mod threshold;
mod ticks;
mod traits;

pub use extra::{IdentityScale, PiecewiseScale, RadialScale};
pub use linear::LinearScale;
pub use log::LogScale;
pub use ordinal::{BandScale, OrdinalScale, PointScale};
pub use pow::{PowScale, SqrtScale, sqrt_scale};
pub use quantile::QuantileScale;
pub use quantize::QuantizeScale;
pub use sequential::{
    DivergingScale, SequentialLogScale, SequentialPowScale, SequentialScale, SequentialSymlogScale,
};
pub use symlog::SymlogScale;
pub use threshold::ThresholdScale;
pub use ticks::{generate_linear_ticks, generate_log_ticks, nice_number};
pub use traits::Scale;
