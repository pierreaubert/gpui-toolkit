pub mod chromatic;
mod hcl;
mod interpolate;
mod parse;
pub mod rgb;
pub mod scheme;
pub mod spaces;

pub use chromatic::{DivergingScale, DivergingScheme, SequentialScale, SequentialScheme};
pub use hcl::{Hcl, Lab};
pub use interpolate::{interpolate_colors, sequential_color};
pub use rgb::D3Color;
pub use scheme::ColorScheme;
pub use spaces::{Cubehelix, Oklab, Oklch};
