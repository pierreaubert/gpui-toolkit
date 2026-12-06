//! Geographic projections
//!
//! This module provides various map projections for transforming
//! spherical coordinates (longitude, latitude) to planar coordinates (x, y).

mod albers;
mod conic_equal_area;
mod equal_earth;
mod equirectangular;
mod mercator;
mod natural_earth1;
mod orthographic;
mod projection_config;
mod sphere_rotation;
mod stereographic;
#[cfg(test)]
mod tests;
mod transverse_mercator;

pub use albers::*;
pub use conic_equal_area::*;
pub use equal_earth::*;
pub use equirectangular::*;
pub use mercator::*;
pub use natural_earth1::*;
pub use orthographic::*;
pub use projection_config::*;
pub use sphere_rotation::*;
pub use stereographic::*;
pub use transverse_mercator::*;

/// Trait for geographic projections.
///
/// Projections transform spherical coordinates (longitude, latitude) to
/// planar coordinates (x, y) and vice versa.
pub trait Projection: Clone {
    /// Project a point from geographic coordinates to planar coordinates.
    ///
    /// # Arguments
    /// * `lon` - Longitude in degrees
    /// * `lat` - Latitude in degrees
    ///
    /// # Returns
    /// Projected (x, y) coordinates
    fn project(&self, lon: f64, lat: f64) -> (f64, f64);

    /// Project a point that has already been rotated into the projection's
    /// pre-projection frame.
    ///
    /// `lambda` and `phi` are in radians.  This is used by `GeoPath` after
    /// spherical clipping so that coordinates are not round-tripped through
    /// geographic coordinates, which is numerically unstable near the poles.
    ///
    /// The default implementation falls back to `project`, which is sufficient
    /// for projections that do not suffer from polar round-trip instability.
    fn project_rotated(&self, lambda: f64, phi: f64) -> (f64, f64) {
        let (lon, lat) =
            crate::geo::projection::SphereRotation::from_radians(0.0, 0.0, 0.0).invert(lambda, phi);
        self.project(lon.to_degrees(), lat.to_degrees())
    }

    /// Inverse projection from planar coordinates to geographic coordinates.
    ///
    /// # Arguments
    /// * `x` - X coordinate
    /// * `y` - Y coordinate
    ///
    /// # Returns
    /// `Some((lon, lat))` if invertible, `None` otherwise
    fn invert(&self, x: f64, y: f64) -> Option<(f64, f64)>;

    /// Get the current scale factor.
    fn scale(&self) -> f64;

    /// Set the scale factor.
    fn set_scale(&mut self, scale: f64);

    /// Get the translation (center) offset.
    fn translate(&self) -> (f64, f64);

    /// Set the translation offset.
    fn set_translate(&mut self, x: f64, y: f64);

    /// Get the center coordinates (longitude, latitude).
    fn center(&self) -> (f64, f64);

    /// Set the center coordinates.
    fn set_center(&mut self, lon: f64, lat: f64);

    /// Get the rotation angles (lambda, phi, gamma).
    fn rotate(&self) -> (f64, f64, f64);

    /// Set the rotation angles.
    fn set_rotate(&mut self, lambda: f64, phi: f64, gamma: f64);

    /// Rotation applied by the stream pipeline before clipping and raw
    /// projection, i.e. the input frame `project_rotated` expects.
    ///
    /// This equals `rotate()` except for composed projections: transverse
    /// Mercator is a Mercator core with an internal +90° gamma offset (like
    /// d3's `recenter` composition), so its stream rotation differs from the
    /// user-facing angles.
    fn stream_rotation(&self) -> (f64, f64, f64) {
        self.rotate()
    }

    /// Check whether a point is visible (not clipped) for this projection.
    ///
    /// Returns `true` for projections without a clip angle. For azimuthal
    /// projections (orthographic, stereographic), returns `false` when the
    /// point's angular distance from the projection center exceeds `clip_angle`.
    ///
    /// This mirrors D3's pre-clip stream stage: `project()` always returns
    /// valid coordinates; visibility is checked separately so that callers
    /// like `GeoPath` can decide how to handle clipped segments.
    fn is_visible(&self, _lon: f64, _lat: f64) -> bool {
        true
    }

    /// Optional spherical clip angle (degrees) for this projection.
    ///
    /// Projections such as Orthographic and Stereographic clip geometry to a
    /// small circle around the projection center. `None` means no small-circle
    /// clipping; `GeoPath` will instead cut along the antimeridian.
    fn clip_angle(&self) -> Option<f64> {
        None
    }

    /// Optional rectangular clip extent in geographic coordinates.
    ///
    /// Points outside `((min_lon, min_lat), (max_lon, max_lat))` are clipped
    /// before projection. Cylindrical projections such as Mercator and
    /// Equirectangular use this to avoid infinite coordinates at the poles and
    /// to draw clean edges at the antimeridian instead of closing chords.
    fn clip_extent(&self) -> Option<((f64, f64), (f64, f64))> {
        None
    }

    /// Optional longitude around which path rendering should unwrap coordinates.
    ///
    /// For projections that are periodic in longitude (Mercator,
    /// Equirectangular, Transverse Mercator), returning `Some(central_lon)`
    /// tells `GeoPath` to normalize each ring's longitudes into
    /// `[central_lon - 180, central_lon + 180]` before projecting. This avoids
    /// spurious antimeridian jumps that produce closing chords across the map
    /// when the viewport is rotated or centered.
    fn longitude_unwrap_center(&self) -> Option<f64> {
        None
    }
}
