use super::super::{HALF_PI, radians};
use super::Projection;
use super::projection_config::{ProjectionConfig, apply_rotation, invert_rotation};

/// Equal Earth pseudocylindrical equal-area projection (`d3.geoEqualEarth`).
///
/// Introduced by Bojan Šavrič, Tom Patterson, and Bernhard Jenny (2018).
#[derive(Clone, Debug)]
pub struct EqualEarth {
    pub(super) config: ProjectionConfig,
}

impl Default for EqualEarth {
    fn default() -> Self {
        Self::new()
    }
}

impl EqualEarth {
    const A1: f64 = 1.340_264;
    const A2: f64 = -0.081_106;
    const A3: f64 = 0.000_893;
    const A4: f64 = 0.003_796;
    const M: f64 = 0.866_025_403_784_438_6; // sqrt(3) / 2

    /// Create a new Equal Earth projection with D3 default scale (`177.158`).
    pub fn new() -> Self {
        Self {
            config: ProjectionConfig {
                scale: 177.158,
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
        let l = (Self::M * phi.sin()).clamp(-1.0, 1.0).asin();
        let l2 = l * l;
        let l6 = l2 * l2 * l2;
        let x = lambda * l.cos()
            / (Self::M
                * (Self::A1 + 3.0 * Self::A2 * l2 + l6 * (7.0 * Self::A3 + 9.0 * Self::A4 * l2)));
        let y = l * (Self::A1 + Self::A2 * l2 + l6 * (Self::A3 + Self::A4 * l2));
        (x, y)
    }

    pub(super) fn invert_raw(x: f64, y: f64) -> Option<(f64, f64)> {
        let max_l = Self::M.asin();
        let max_l2 = max_l * max_l;
        let max_l6 = max_l2 * max_l2 * max_l2;
        let max_y =
            max_l * (Self::A1 + Self::A2 * max_l2 + max_l6 * (Self::A3 + Self::A4 * max_l2));
        if !x.is_finite() || !y.is_finite() || y.abs() > max_y + 1e-7 {
            return None;
        }

        let mut l = y.clamp(-max_l, max_l);
        for _ in 0..16 {
            let l2 = l * l;
            let l6 = l2 * l2 * l2;
            let fy = l * (Self::A1 + Self::A2 * l2 + l6 * (Self::A3 + Self::A4 * l2)) - y;
            let dfy = Self::A1 + 3.0 * Self::A2 * l2 + l6 * (7.0 * Self::A3 + 9.0 * Self::A4 * l2);
            let delta = fy / dfy;
            l -= delta;
            if delta.abs() < 1e-12 {
                break;
            }
        }

        let sin_phi = l.sin() / Self::M;
        if sin_phi.abs() > 1.0 + 1e-7 {
            return None;
        }
        let phi = sin_phi.clamp(-1.0, 1.0).asin();
        let l2 = l * l;
        let l6 = l2 * l2 * l2;
        let lambda = Self::M
            * x
            * (Self::A1 + 3.0 * Self::A2 * l2 + l6 * (7.0 * Self::A3 + 9.0 * Self::A4 * l2))
            / l.cos();
        Some((lambda, phi))
    }
}

impl Projection for EqualEarth {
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
