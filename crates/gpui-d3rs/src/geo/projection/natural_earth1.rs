use super::super::{HALF_PI, radians};
use super::Projection;
use super::projection_config::{ProjectionConfig, apply_rotation, invert_rotation};

/// Natural Earth I pseudocylindrical compromise projection (`d3.geoNaturalEarth1`).
///
/// Designed by Tom Patterson for world maps.
#[derive(Clone, Debug)]
pub struct NaturalEarth1 {
    pub(super) config: ProjectionConfig,
}

impl Default for NaturalEarth1 {
    fn default() -> Self {
        Self::new()
    }
}

impl NaturalEarth1 {
    const A0: f64 = 0.8707;
    const A1: f64 = -0.131_979;
    const A2: f64 = -0.013_791;
    const A3: f64 = 0.003_971;
    const A4: f64 = -0.001_529;
    const B0: f64 = 1.007_226;
    const B1: f64 = 0.015_085;
    const B2: f64 = -0.044_475;
    const B3: f64 = 0.028_874;
    const B4: f64 = -0.005_916;

    /// Create a new Natural Earth I projection with D3 default scale (`175.295`).
    pub fn new() -> Self {
        Self {
            config: ProjectionConfig {
                scale: 175.295,
                ..Default::default()
            },
        }
    }

    /// Set the scale factor.
    pub fn scale(mut self, scale: f64) -> Self {
        self.config.scale = scale;
        self
    }

    /// Set the translation offset.
    pub fn translate(mut self, x: f64, y: f64) -> Self {
        self.config.translate = (x, y);
        self
    }

    /// Set the center coordinates.
    pub fn center(mut self, lon: f64, lat: f64) -> Self {
        self.config.center = (lon, lat);
        self
    }

    /// Set the rotation angles.
    pub fn rotate(mut self, lambda: f64, phi: f64, gamma: f64) -> Self {
        self.config.rotate = (lambda, phi, gamma);
        self
    }

    pub(super) fn project_raw(lambda: f64, phi: f64) -> (f64, f64) {
        let phi = phi.clamp(-HALF_PI, HALF_PI);
        let phi2 = phi * phi;
        let phi4 = phi2 * phi2;
        let x = lambda
            * (Self::A0
                + phi2 * (Self::A1 + phi2 * (Self::A2 + phi4 * phi2 * (Self::A3 + Self::A4 * phi2))));
        let y = phi * (Self::B0 + phi2 * (Self::B1 + phi4 * (Self::B2 + Self::B3 * phi2 + Self::B4 * phi4)));
        (x, y)
    }

    pub(super) fn invert_raw(x: f64, y: f64) -> Option<(f64, f64)> {
        let (_, max_y) = Self::project_raw(0.0, HALF_PI);
        if !x.is_finite() || !y.is_finite() || y.abs() > max_y + 1e-7 {
            return None;
        }

        let mut phi = y.clamp(-HALF_PI, HALF_PI);
        for _ in 0..25 {
            let phi2 = phi * phi;
            let phi4 = phi2 * phi2;
            let fy = phi
                * (Self::B0
                    + phi2 * (Self::B1 + phi4 * (Self::B2 + Self::B3 * phi2 + Self::B4 * phi4)))
                - y;
            let dfy = Self::B0
                + phi2
                    * (3.0 * Self::B1
                        + phi4 * (7.0 * Self::B2 + 9.0 * Self::B3 * phi2 + 11.0 * Self::B4 * phi4));
            let delta = fy / dfy;
            phi -= delta;
            if delta.abs() < 1e-12 {
                break;
            }
        }
        phi = phi.clamp(-HALF_PI, HALF_PI);
        let phi2 = phi * phi;
        let phi4 = phi2 * phi2;
        let denom = Self::A0
            + phi2 * (Self::A1 + phi2 * (Self::A2 + phi4 * phi2 * (Self::A3 + Self::A4 * phi2)));
        Some((x / denom, phi))
    }
}

impl Projection for NaturalEarth1 {
    fn project(&self, lon: f64, lat: f64) -> (f64, f64) {
        let (lambda, phi) = apply_rotation(&self.config, lon, lat);
        self.project_rotated(lambda, phi)
    }

    fn project_rotated(&self, lambda: f64, phi: f64) -> (f64, f64) {
        let (x, y) = Self::project_raw(lambda, phi);
        let (cx, cy) =
            Self::project_raw(radians(self.config.center.0), radians(self.config.center.1));
        (
            self.config.translate.0 + self.config.scale * (x - cx),
            self.config.translate.1 - self.config.scale * (y - cy),
        )
    }

    fn invert(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (cx, cy) =
            Self::project_raw(radians(self.config.center.0), radians(self.config.center.1));
        let xr = (x - self.config.translate.0) / self.config.scale + cx;
        let yr = -(y - self.config.translate.1) / self.config.scale + cy;
        let (lambda, phi) = Self::invert_raw(xr, yr)?;
        Some(invert_rotation(&self.config, lambda, phi))
    }

    fn scale(&self) -> f64 {
        self.config.scale
    }

    fn set_scale(&mut self, scale: f64) {
        self.config.scale = scale;
    }

    fn translate(&self) -> (f64, f64) {
        self.config.translate
    }

    fn set_translate(&mut self, x: f64, y: f64) {
        self.config.translate = (x, y);
    }

    fn center(&self) -> (f64, f64) {
        self.config.center
    }

    fn set_center(&mut self, lon: f64, lat: f64) {
        self.config.center = (lon, lat);
    }

    fn rotate(&self) -> (f64, f64, f64) {
        self.config.rotate
    }

    fn set_rotate(&mut self, lambda: f64, phi: f64, gamma: f64) {
        self.config.rotate = (lambda, phi, gamma);
    }

    fn longitude_unwrap_center(&self) -> Option<f64> {
        Some(self.config.rotate.0)
    }
}
