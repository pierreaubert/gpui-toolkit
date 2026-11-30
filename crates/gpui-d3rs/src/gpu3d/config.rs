//! Configuration for 3D surface rendering

use glam::Vec3;

/// Available colormaps for surface visualization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colormap {
    /// Viridis sequential palette.
    #[default]
    Viridis,
    /// Plasma sequential palette.
    Plasma,
    /// Inferno sequential palette.
    Inferno,
    /// Turbo rainbow palette.
    Turbo,
    /// Coolwarm diverging palette.
    CoolWarm,
    /// Spinorama contour palette, from blue at low SPL to red at high SPL.
    Spinorama,
    /// Magma sequential palette.
    Magma,
    /// Blue-white-red diverging palette.
    Heat,
}

impl Colormap {
    pub(super) const ALL: [Self; 8] = [
        Self::Viridis,
        Self::Plasma,
        Self::Inferno,
        Self::Turbo,
        Self::CoolWarm,
        Self::Spinorama,
        Self::Magma,
        Self::Heat,
    ];

    /// Return the shared CPU and shader color stops.
    pub(super) fn stops(self) -> Option<&'static [u32]> {
        match self {
            Self::Viridis => Some(&[
                0x440154, 0x482878, 0x3e4a89, 0x31688e, 0x26838f, 0x1f9e89, 0x35b779, 0x6ece58,
                0xb5de2b, 0xfde725,
            ]),
            Self::Plasma => Some(&[
                0x0d0887, 0x46039f, 0x7201a8, 0x9c179e, 0xbd3786, 0xd8576b, 0xed7953, 0xfb9f3a,
                0xfdca26, 0xf0f921,
            ]),
            Self::Inferno => Some(&[
                0x000004, 0x1b0c41, 0x4a0c6b, 0x781c6d, 0xa52c60, 0xcf4446, 0xed6925, 0xfb9b06,
                0xf7d13d, 0xfcffa4,
            ]),
            Self::CoolWarm => Some(&[
                0x3b4cc0, 0x6688ee, 0x99bbff, 0xc9d8ef, 0xf7f7f7, 0xf6cdc4, 0xee9977, 0xd6604d,
                0xb40426,
            ]),
            Self::Spinorama => Some(&[
                0x0000a8, 0x0000c8, 0x004aff, 0x0098ff, 0x4affa1, 0xa1ff4a, 0xffff00, 0xea9f00,
                0xff4a00, 0xde4a00, 0xfd0e0d,
            ]),
            Self::Magma => Some(&[
                0x000004, 0x180f3d, 0x440f76, 0x721f81, 0x9e2f7f, 0xcd4071, 0xf1605d, 0xfd9668,
                0xfeca8d, 0xfcfdbf,
            ]),
            Self::Heat => Some(&[0x0571b0, 0xf7f7f7, 0xca0020]),
            Self::Turbo => None,
        }
    }

    /// Return the palette identifier used by the shader.
    pub fn shader_index(&self) -> u32 {
        match self {
            Self::Viridis => 0,
            Self::Plasma => 1,
            Self::Inferno => 2,
            Self::Turbo => 3,
            Self::CoolWarm => 4,
            Self::Spinorama => 5,
            Self::Magma => 6,
            Self::Heat => 7,
        }
    }

    /// Return the RGB color at a normalized position.
    pub fn color_at(&self, t: f32) -> (f32, f32, f32) {
        let t = t.clamp(0.0, 1.0);
        if let Some(stops) = self.stops() {
            let position = t * (stops.len() - 1) as f32;
            let index = (position as usize).min(stops.len() - 2);
            let left = crate::color::D3Color::from_hex(stops[index]);
            let right = crate::color::D3Color::from_hex(stops[index + 1]);
            let color = left.interpolate(&right, position - index as f32);
            return (color.r, color.g, color.b);
        }
        // Turbo uses the same polynomial as the GPU shader.
        let r = (0.13572
            + t * (4.6153 + t * (-42.6592 + t * (138.5676 + t * (-152.3494 + t * 59.2859)))))
            .clamp(0.0, 1.0);
        let g = (0.09140
            + t * (2.2537 + t * (0.6487 + t * (-23.3910 + t * (38.3522 - t * 18.0858)))))
            .clamp(0.0, 1.0);
        let b = (0.10667
            + t * (12.5925 + t * (-60.5820 + t * (109.7316 + t * (-88.2949 + t * 26.7236)))))
            .clamp(0.0, 1.0);
        (r, g, b)
    }
}

/// Type of 3D surface plot
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfacePlotType {
    /// Standard Cartesian plot (X, Y, Z)
    #[default]
    Cartesian,
    /// Spherical plot (Globe/Balloon)
    Spherical,
}

/// Configuration for 3D surface rendering
#[derive(Debug, Clone)]
pub struct Surface3DConfig {
    /// Colormap for surface coloring
    pub colormap: Colormap,
    /// Number of equal-width color bands. Zero or one uses a continuous scale.
    pub color_bands: u32,
    /// Show wireframe overlay
    pub wireframe: bool,
    /// Wireframe color (RGB)
    pub wireframe_color: [f32; 3],
    /// Background color (RGB)
    pub background_color: [f32; 3],
    /// Ambient lighting intensity (0.0 - 1.0)
    pub ambient: f32,
    /// Diffuse lighting intensity (0.0 - 1.0)
    pub diffuse: f32,
    /// Light direction (will be normalized)
    pub light_direction: Vec3,
    /// Enable anti-aliasing (MSAA)
    pub msaa_samples: u32,
    /// Initial camera distance
    pub camera_distance: f32,
    /// Initial camera azimuth (degrees)
    pub camera_azimuth: f32,
    /// Initial camera elevation (degrees)
    pub camera_elevation: f32,
    /// Show axis labels
    pub show_axes: bool,
    /// Multiplier for axis title and tick text sizes. Defaults to 1.0.
    pub axis_text_scale: f32,
    /// Show colorbar legend
    pub show_colorbar: bool,
    /// Render axis tick labels and titles as world-anchored SDF billboards
    /// in the wgpu pass instead of screen-space GPUI text. Labels stay
    /// upright and readable at every camera angle; the colorbar legend
    /// (a 2D overlay) always stays screen-space. Defaults off.
    pub billboard_labels: bool,
    /// Surface opacity (0.0 - 1.0)
    pub opacity: f32,
    /// Show isolines projection
    pub isolines: bool,
    /// Isoline step size (normalized 0-1)
    pub isoline_step: f32,
    /// Isoline stroke width in screen pixels
    pub isoline_width_px: f32,
    /// Isoline opacity (0.0 - 1.0)
    pub isoline_opacity: f32,
    /// Isoline color (RGB)
    pub isoline_color: [f32; 3],
    /// Scalar-field upsample factor for projected isoline polylines
    pub isoline_upsample_factor: usize,
    /// Plot type (Cartesian or Spherical)
    pub plot_type: SurfacePlotType,
    /// Show grid/bounding box
    pub show_grid: bool,
}

impl Default for Surface3DConfig {
    fn default() -> Self {
        Self {
            colormap: Colormap::Viridis,
            color_bands: 0,
            wireframe: false,
            wireframe_color: [0.2, 0.2, 0.2],
            background_color: [0.1, 0.1, 0.12],
            ambient: 0.3,
            diffuse: 0.7,
            light_direction: Vec3::new(1.0, 1.0, 1.0),
            msaa_samples: 4,
            camera_distance: 5.0,
            camera_azimuth: 45.0,
            camera_elevation: 30.0,
            show_axes: true,
            axis_text_scale: 1.0,
            show_colorbar: true,
            billboard_labels: false,
            opacity: 1.0,
            isolines: false,
            isoline_step: 0.05,
            isoline_width_px: 1.25,
            isoline_opacity: 0.8,
            isoline_color: [0.0, 0.0, 0.0],
            isoline_upsample_factor: 2,
            plot_type: SurfacePlotType::Cartesian,
            show_grid: true,
        }
    }
}

impl Surface3DConfig {
    /// Create a new configuration with default settings
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a 3D surface configuration from design-system interaction defaults.
    #[cfg(feature = "gpui")]
    pub fn from_design(design: &gpui_design::DesignSystem) -> Self {
        Self {
            isoline_width_px: design.interaction.border_width.max(1.25),
            ..Self::default()
        }
    }

    /// Set the colormap
    pub fn colormap(mut self, colormap: Colormap) -> Self {
        self.colormap = colormap;
        self
    }

    /// Set the number of color bands without changing the surface geometry.
    pub fn color_bands(mut self, count: u32) -> Self {
        self.color_bands = count;
        self
    }

    /// Enable or disable wireframe overlay
    pub fn wireframe(mut self, enabled: bool) -> Self {
        self.wireframe = enabled;
        self
    }

    /// Set wireframe color
    pub fn wireframe_color(mut self, r: f32, g: f32, b: f32) -> Self {
        self.wireframe_color = [r, g, b];
        self
    }

    /// Set background color
    pub fn background_color(mut self, r: f32, g: f32, b: f32) -> Self {
        self.background_color = [r, g, b];
        self
    }

    /// Set ambient lighting (0.0 - 1.0)
    pub fn ambient(mut self, ambient: f32) -> Self {
        self.ambient = ambient.clamp(0.0, 1.0);
        self
    }

    /// Set diffuse lighting (0.0 - 1.0)
    pub fn diffuse(mut self, diffuse: f32) -> Self {
        self.diffuse = diffuse.clamp(0.0, 1.0);
        self
    }

    /// Set light direction
    pub fn light_direction(mut self, x: f32, y: f32, z: f32) -> Self {
        self.light_direction = Vec3::new(x, y, z).normalize();
        self
    }

    /// Set MSAA sample count (1, 2, 4, or 8)
    pub fn msaa_samples(mut self, samples: u32) -> Self {
        self.msaa_samples = match samples {
            1 | 2 | 4 | 8 => samples,
            _ => 4,
        };
        self
    }

    /// Set initial camera position
    pub fn camera_position(mut self, distance: f32, azimuth_deg: f32, elevation_deg: f32) -> Self {
        self.camera_distance = distance;
        self.camera_azimuth = azimuth_deg;
        self.camera_elevation = elevation_deg;
        self
    }

    /// Enable or disable axis display
    pub fn show_axes(mut self, enabled: bool) -> Self {
        self.show_axes = enabled;
        self
    }

    /// Scales axis text in the projected label and billboard renderers.
    pub fn axis_text_scale(mut self, scale: f32) -> Self {
        self.axis_text_scale = scale;
        self
    }

    pub(super) fn effective_axis_text_scale(&self) -> f32 {
        if self.axis_text_scale.is_finite() && self.axis_text_scale > 0.0 {
            self.axis_text_scale
        } else {
            1.0
        }
    }

    /// Show colorbar legend
    pub fn show_colorbar(mut self, enabled: bool) -> Self {
        self.show_colorbar = enabled;
        self
    }

    /// Render axis labels as world-anchored SDF billboards in the wgpu pass
    /// instead of screen-space GPUI text
    pub fn billboard_labels(mut self, enabled: bool) -> Self {
        self.billboard_labels = enabled;
        self
    }

    /// Set surface opacity (0.0 - 1.0)
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Enable or disable isolines
    pub fn isolines(mut self, enabled: bool) -> Self {
        self.isolines = enabled;
        self
    }

    /// Set isoline step size (in normalized 0-1 range)
    pub fn isoline_step(mut self, step: f32) -> Self {
        self.isoline_step = step.clamp(0.001, 1.0);
        self
    }

    /// Set isoline width in screen pixels
    pub fn isoline_width_px(mut self, width: f32) -> Self {
        self.isoline_width_px = width.clamp(0.25, 16.0);
        self
    }

    /// Set isoline opacity
    pub fn isoline_opacity(mut self, opacity: f32) -> Self {
        self.isoline_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set isoline color
    pub fn isoline_color(mut self, r: f32, g: f32, b: f32) -> Self {
        self.isoline_color = [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)];
        self
    }

    /// Set scalar-field upsample factor for projected isoline polylines
    pub fn isoline_upsample_factor(mut self, factor: usize) -> Self {
        self.isoline_upsample_factor = factor.clamp(1, 8);
        self
    }

    /// Set plot type
    pub fn plot_type(mut self, plot_type: SurfacePlotType) -> Self {
        self.plot_type = plot_type;
        self
    }

    /// Enable or disable grid/bounding box display
    pub fn show_grid(mut self, enabled: bool) -> Self {
        self.show_grid = enabled;
        self
    }

    /// Get normalized light direction
    pub fn normalized_light_direction(&self) -> Vec3 {
        self.light_direction.normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Surface3DConfig::default();
        assert_eq!(config.colormap, Colormap::Viridis);
        assert!(!config.wireframe);
        assert!(config.ambient > 0.0);
        assert!(config.diffuse > 0.0);
        assert!(config.isoline_width_px > 0.0);
    }

    #[test]
    fn test_builder_pattern() {
        let config = Surface3DConfig::new()
            .colormap(Colormap::Plasma)
            .wireframe(true)
            .ambient(0.5)
            .diffuse(0.5)
            .camera_position(5.0, 60.0, 45.0);

        assert_eq!(config.colormap, Colormap::Plasma);
        assert!(config.wireframe);
        assert!((config.ambient - 0.5).abs() < 0.01);
        assert!((config.camera_distance - 5.0).abs() < 0.01);
    }

    #[test]
    fn test_ambient_clamping() {
        let config = Surface3DConfig::new().ambient(1.5);
        assert!((config.ambient - 1.0).abs() < 0.01);

        let config = Surface3DConfig::new().ambient(-0.5);
        assert!((config.ambient - 0.0).abs() < 0.01);
    }

    #[test]
    fn test_msaa_validation() {
        let config = Surface3DConfig::new().msaa_samples(3);
        assert_eq!(config.msaa_samples, 4); // Should default to 4

        let config = Surface3DConfig::new().msaa_samples(8);
        assert_eq!(config.msaa_samples, 8);
    }

    #[test]
    fn test_isoline_controls_are_clamped() {
        let config = Surface3DConfig::new()
            .isoline_step(0.0)
            .isoline_width_px(0.0)
            .isoline_opacity(2.0)
            .isoline_color(-1.0, 0.5, 2.0);

        assert_eq!(config.isoline_step, 0.001);
        assert_eq!(config.isoline_width_px, 0.25);
        assert_eq!(config.isoline_opacity, 1.0);
        assert_eq!(config.isoline_color, [0.0, 0.5, 1.0]);
    }
}
