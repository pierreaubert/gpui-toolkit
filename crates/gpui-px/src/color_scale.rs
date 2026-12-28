//! Color scales for heatmaps, contours, and isolines.

use d3rs::color::D3Color;
use d3rs::color::chromatic::{DivergingScheme, SequentialScheme};
use std::sync::{Arc, OnceLock};

/// Color scale for 2D visualizations (heatmaps, contours) and continuous scatter channels.
#[derive(Clone, Default)]
pub enum ColorScale {
    /// Viridis - perceptually uniform, colorblind-friendly (purple → yellow).
    #[default]
    Viridis,
    /// Plasma - perceptually uniform (purple → orange → yellow).
    Plasma,
    /// Inferno - perceptually uniform (black → purple → orange → yellow).
    Inferno,
    /// Magma - perceptually uniform (black → purple → orange → white).
    Magma,
    /// Heat - diverging (blue → white → red).
    Heat,
    /// Coolwarm - diverging (cool blue → neutral → warm red).
    Coolwarm,
    /// Greys - sequential grayscale (white → black).
    Greys,
    /// Cividis - CVD-optimized perceptually uniform sequential ramp (D3 v7).
    Cividis,
    /// Turbo - high-contrast rainbow sequential ramp (D3 v7).
    Turbo,
    /// Warm - perceptually uniform warm sequential ramp (D3 v7).
    Warm,
    /// Cool - perceptually uniform cool sequential ramp (D3 v7).
    Cool,
    /// `YlGnBu` - yellow → green → blue sequential ramp (D3 v7).
    YlGnBu,
    /// `YlOrRd` - yellow → orange → red sequential ramp (D3 v7).
    YlOrRd,
    /// `RdBu` - red → white → blue diverging ramp (D3 v7).
    RdBu,
    /// Spectral - spectral diverging ramp (D3 v7).
    Spectral,
    /// Sinebow - cyclical sine-wave rainbow ramp (D3 v7).
    Sinebow,
    /// Custom color scale function.
    Custom(Arc<dyn Fn(f64) -> D3Color + Send + Sync>),
}

impl std::fmt::Debug for ColorScale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ColorScale::Viridis => write!(f, "ColorScale::Viridis"),
            ColorScale::Plasma => write!(f, "ColorScale::Plasma"),
            ColorScale::Inferno => write!(f, "ColorScale::Inferno"),
            ColorScale::Magma => write!(f, "ColorScale::Magma"),
            ColorScale::Heat => write!(f, "ColorScale::Heat"),
            ColorScale::Coolwarm => write!(f, "ColorScale::Coolwarm"),
            ColorScale::Greys => write!(f, "ColorScale::Greys"),
            ColorScale::Cividis => write!(f, "ColorScale::Cividis"),
            ColorScale::Turbo => write!(f, "ColorScale::Turbo"),
            ColorScale::Warm => write!(f, "ColorScale::Warm"),
            ColorScale::Cool => write!(f, "ColorScale::Cool"),
            ColorScale::YlGnBu => write!(f, "ColorScale::YlGnBu"),
            ColorScale::YlOrRd => write!(f, "ColorScale::YlOrRd"),
            ColorScale::RdBu => write!(f, "ColorScale::RdBu"),
            ColorScale::Spectral => write!(f, "ColorScale::Spectral"),
            ColorScale::Sinebow => write!(f, "ColorScale::Sinebow"),
            ColorScale::Custom(_) => write!(f, "ColorScale::Custom(...)"),
        }
    }
}

impl ColorScale {
    /// Stable shader colormap numbering shared with d3rs GPU renderers.
    pub fn to_colormap_index(&self) -> u32 {
        match self {
            Self::Viridis => 0,
            Self::Plasma => 1,
            Self::Inferno => 2,
            Self::Magma => 3,
            Self::Heat => 4,
            Self::Coolwarm => 5,
            Self::Greys => 6,
            Self::Cividis => 7,
            Self::Turbo => 8,
            Self::Warm => 9,
            Self::Cool => 10,
            Self::YlGnBu => 11,
            Self::YlOrRd => 12,
            Self::RdBu => 13,
            Self::Spectral => 14,
            Self::Sinebow => 15,
            Self::Custom(_) => 0,
        }
    }

    /// Sample 256 evenly spaced RGBA stops across `[0.0, 1.0]` for GPU 1D LUT
    /// textures and buffers. Non-finite channel values are sanitized to `0.0`.
    #[must_use]
    pub fn sample_lut_rgba_f32(&self) -> [[f32; 4]; 256] {
        let sanitize = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        std::array::from_fn(|i| {
            let t = f64::from(i as u32) / 255.0;
            let c = self.map(t);
            [
                sanitize(c.r),
                sanitize(c.g),
                sanitize(c.b),
                sanitize(c.a),
            ]
        })
    }
    /// Create a custom color scale from a function.
    ///
    /// The function should map values in [0, 1] to colors.
    pub fn custom<F>(f: F) -> Self
    where
        F: Fn(f64) -> D3Color + Send + Sync + 'static,
    {
        ColorScale::Custom(Arc::new(f))
    }

    /// Convert to a function that maps [0, 1] → `D3Color`.
    pub fn to_fn(&self) -> impl Fn(f64) -> D3Color + Send + Sync + Clone + 'static {
        let scale = self.clone();
        move |t: f64| scale.map(t)
    }

    /// Map a value in [0, 1] to a color.
    pub fn map(&self, t: f64) -> D3Color {
        let t = t.clamp(0.0, 1.0);

        match self {
            ColorScale::Viridis => viridis(t),
            ColorScale::Plasma => plasma(t),
            ColorScale::Inferno => inferno(t),
            ColorScale::Magma => magma(t),
            ColorScale::Heat => heat(t),
            ColorScale::Coolwarm => coolwarm(t),
            ColorScale::Greys => greys(t),
            ColorScale::Cividis => cividis(t),
            ColorScale::Turbo => turbo(t),
            ColorScale::Warm => warm(t),
            ColorScale::Cool => cool(t),
            ColorScale::YlGnBu => yl_gn_bu(t),
            ColorScale::YlOrRd => yl_or_rd(t),
            ColorScale::RdBu => rd_bu(t),
            ColorScale::Spectral => spectral(t),
            ColorScale::Sinebow => sinebow(t),
            ColorScale::Custom(f) => f(t),
        }
    }
}

// Helper function to interpolate between colors in a palette
fn interpolate_palette(t: f64, colors: &[D3Color]) -> D3Color {
    if colors.len() < 2 {
        return colors
            .first()
            .copied()
            .unwrap_or(D3Color::from_hex(0x000000));
    }
    let idx = (t * (colors.len() - 1) as f64) as usize;
    let idx = idx.min(colors.len() - 2);
    let local_t = (t * (colors.len() - 1) as f64) - idx as f64;
    colors[idx].interpolate(&colors[idx + 1], local_t as f32)
}

/// Viridis colormap (matplotlib/d3)
fn viridis(t: f64) -> D3Color {
    let colors = [
        D3Color::from_hex(0x440154),
        D3Color::from_hex(0x482878),
        D3Color::from_hex(0x3e4a89),
        D3Color::from_hex(0x31688e),
        D3Color::from_hex(0x26838f),
        D3Color::from_hex(0x1f9e89),
        D3Color::from_hex(0x35b779),
        D3Color::from_hex(0x6ece58),
        D3Color::from_hex(0xb5de2b),
        D3Color::from_hex(0xfde725),
    ];
    interpolate_palette(t, &colors)
}

/// Plasma colormap (matplotlib/d3)
fn plasma(t: f64) -> D3Color {
    let colors = [
        D3Color::from_hex(0x0d0887),
        D3Color::from_hex(0x46039f),
        D3Color::from_hex(0x7201a8),
        D3Color::from_hex(0x9c179e),
        D3Color::from_hex(0xbd3786),
        D3Color::from_hex(0xd8576b),
        D3Color::from_hex(0xed7953),
        D3Color::from_hex(0xfb9f3a),
        D3Color::from_hex(0xfdca26),
        D3Color::from_hex(0xf0f921),
    ];
    interpolate_palette(t, &colors)
}

/// Inferno colormap (matplotlib/d3)
fn inferno(t: f64) -> D3Color {
    let colors = [
        D3Color::from_hex(0x000004),
        D3Color::from_hex(0x1b0c41),
        D3Color::from_hex(0x4a0c6b),
        D3Color::from_hex(0x781c6d),
        D3Color::from_hex(0xa52c60),
        D3Color::from_hex(0xcf4446),
        D3Color::from_hex(0xed6925),
        D3Color::from_hex(0xfb9b06),
        D3Color::from_hex(0xf7d13d),
        D3Color::from_hex(0xfcffa4),
    ];
    interpolate_palette(t, &colors)
}

/// Magma colormap (matplotlib/d3)
fn magma(t: f64) -> D3Color {
    let colors = [
        D3Color::from_hex(0x000004),
        D3Color::from_hex(0x180f3d),
        D3Color::from_hex(0x440f76),
        D3Color::from_hex(0x721f81),
        D3Color::from_hex(0x9e2f7f),
        D3Color::from_hex(0xcd4071),
        D3Color::from_hex(0xf1605d),
        D3Color::from_hex(0xfd9668),
        D3Color::from_hex(0xfeca8d),
        D3Color::from_hex(0xfcfdbf),
    ];
    interpolate_palette(t, &colors)
}

/// Heat colormap (blue → white → red)
fn heat(t: f64) -> D3Color {
    if t < 0.5 {
        let local_t = t * 2.0;
        D3Color::from_hex(0x0571b0).interpolate(&D3Color::from_hex(0xf7f7f7), local_t as f32)
    } else {
        let local_t = (t - 0.5) * 2.0;
        D3Color::from_hex(0xf7f7f7).interpolate(&D3Color::from_hex(0xca0020), local_t as f32)
    }
}

/// Coolwarm colormap (diverging)
fn coolwarm(t: f64) -> D3Color {
    let colors = [
        D3Color::from_hex(0x3b4cc0),
        D3Color::from_hex(0x6788ee),
        D3Color::from_hex(0x9abbff),
        D3Color::from_hex(0xc9d7f0),
        D3Color::from_hex(0xedd1c2),
        D3Color::from_hex(0xf7a789),
        D3Color::from_hex(0xe36a53),
        D3Color::from_hex(0xb40426),
    ];
    interpolate_palette(t, &colors)
}

/// Greys colormap (white → black)
fn greys(t: f64) -> D3Color {
    D3Color::from_hex(0xffffff).interpolate(&D3Color::from_hex(0x000000), t as f32)
}

fn cividis(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::cividis).get(t)
}

fn turbo(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::turbo).get(t)
}

fn warm(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::warm).get(t)
}

fn cool(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::cool).get(t)
}

fn yl_gn_bu(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::yl_gn_bu).get(t)
}

fn yl_or_rd(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::yl_or_rd).get(t)
}

fn rd_bu(t: f64) -> D3Color {
    static LUT: OnceLock<Vec<D3Color>> = OnceLock::new();
    let colors = LUT.get_or_init(|| DivergingScheme::rd_bu().sample(33));
    interpolate_palette(t, colors)
}

fn spectral(t: f64) -> D3Color {
    static LUT: OnceLock<Vec<D3Color>> = OnceLock::new();
    let colors = LUT.get_or_init(|| DivergingScheme::spectral().sample(33));
    interpolate_palette(t, colors)
}

fn sinebow(t: f64) -> D3Color {
    static SCALE: OnceLock<d3rs::color::chromatic::SequentialScale> = OnceLock::new();
    SCALE.get_or_init(SequentialScheme::sinebow).get(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_viridis_endpoints() {
        let start = ColorScale::Viridis.map(0.0);
        let end = ColorScale::Viridis.map(1.0);
        // Viridis starts dark purple, ends yellow
        assert!(start.r < 0.3);
        assert!(end.g > 0.8);
    }

    #[test]
    fn test_plasma_endpoints() {
        let start = ColorScale::Plasma.map(0.0);
        let end = ColorScale::Plasma.map(1.0);
        // Plasma starts dark blue, ends light yellow
        assert!(start.b > 0.3);
        assert!(end.r > 0.8);
    }

    #[test]
    fn test_heat_diverging() {
        let low = ColorScale::Heat.map(0.0);
        let mid = ColorScale::Heat.map(0.5);
        let high = ColorScale::Heat.map(1.0);
        // Low is blue, mid is white-ish, high is red
        assert!(low.b > low.r);
        assert!(mid.r > 0.9 && mid.g > 0.9 && mid.b > 0.9);
        assert!(high.r > high.b);
    }

    #[test]
    fn test_greys_endpoints() {
        let start = ColorScale::Greys.map(0.0);
        let end = ColorScale::Greys.map(1.0);
        // Start is white, end is black
        assert!(start.r > 0.99 && start.g > 0.99 && start.b > 0.99);
        assert!(end.r < 0.01 && end.g < 0.01 && end.b < 0.01);
    }

    #[test]
    fn test_custom_scale() {
        let scale = ColorScale::custom(|t| {
            D3Color::from_hex(0xff0000).interpolate(&D3Color::from_hex(0x00ff00), t as f32)
        });
        let mid = scale.map(0.5);
        // Mid should be yellow-ish (red + green)
        assert!(mid.r > 0.4 && mid.g > 0.4);
    }

    #[test]
    fn test_clamp_out_of_bounds() {
        // Values outside [0, 1] should be clamped
        let below = ColorScale::Viridis.map(-0.5);
        let above = ColorScale::Viridis.map(1.5);
        let at_zero = ColorScale::Viridis.map(0.0);
        let at_one = ColorScale::Viridis.map(1.0);

        // Should be clamped to endpoints
        assert_eq!(below.r, at_zero.r);
        assert_eq!(above.r, at_one.r);
    }

    #[test]
    fn test_to_fn() {
        let f = ColorScale::Viridis.to_fn();
        let direct = ColorScale::Viridis.map(0.5);
        let via_fn = f(0.5);
        assert_eq!(direct.r, via_fn.r);
        assert_eq!(direct.g, via_fn.g);
        assert_eq!(direct.b, via_fn.b);
    }

    #[test]
    fn test_default() {
        let scale = ColorScale::default();
        assert!(matches!(scale, ColorScale::Viridis));
    }

    #[test]
    fn test_debug() {
        assert_eq!(format!("{:?}", ColorScale::Viridis), "ColorScale::Viridis");
        assert_eq!(format!("{:?}", ColorScale::Heat), "ColorScale::Heat");
        let custom = ColorScale::custom(|_| D3Color::from_hex(0x000000));
        assert_eq!(format!("{custom:?}"), "ColorScale::Custom(...)");
    }

    #[test]
    fn test_interpolate_palette_single_color() {
        let colors = vec![D3Color::from_hex(0xff0000)];
        let result = interpolate_palette(0.5, &colors);
        assert_eq!(result.r, 1.0);
        assert_eq!(result.g, 0.0);
        assert_eq!(result.b, 0.0);
    }

    #[test]
    fn test_interpolate_palette_two_colors() {
        let colors = vec![D3Color::from_hex(0x000000), D3Color::from_hex(0xffffff)];
        let result = interpolate_palette(0.5, &colors);
        // Midpoint should be gray-ish
        assert!(result.r > 0.4 && result.r < 0.6);
    }

    #[test]
    fn test_interpolate_palette_empty() {
        let colors: Vec<D3Color> = vec![];
        let result = interpolate_palette(0.5, &colors);
        // Should return black when no colors provided
        assert_eq!(result.r, 0.0);
        assert_eq!(result.g, 0.0);
        assert_eq!(result.b, 0.0);
    }

    #[test]
    fn test_interpolate_palette_at_zero() {
        let colors = vec![D3Color::from_hex(0xff0000), D3Color::from_hex(0x0000ff)];
        let result = interpolate_palette(0.0, &colors);
        assert!(result.r > 0.9);
        assert!(result.b < 0.1);
    }

    #[test]
    fn test_interpolate_palette_at_one() {
        let colors = vec![D3Color::from_hex(0xff0000), D3Color::from_hex(0x0000ff)];
        let result = interpolate_palette(1.0, &colors);
        assert!(result.r < 0.1);
        assert!(result.b > 0.9);
    }

    #[test]
    fn test_inferno_endpoints() {
        let start = ColorScale::Inferno.map(0.0);
        let end = ColorScale::Inferno.map(1.0);
        // Inferno starts black, ends bright yellow/white
        assert!(start.r < 0.1 && start.g < 0.1 && start.b < 0.1);
        assert!(end.r > 0.9 && end.g > 0.9);
    }

    #[test]
    fn test_magma_endpoints() {
        let start = ColorScale::Magma.map(0.0);
        let end = ColorScale::Magma.map(1.0);
        // Magma starts black, ends bright yellow/white
        assert!(start.r < 0.1 && start.g < 0.1 && start.b < 0.1);
        assert!(end.r > 0.9 && end.g > 0.9);
    }

    #[test]
    fn test_coolwarm_endpoints() {
        let low = ColorScale::Coolwarm.map(0.0);
        let mid = ColorScale::Coolwarm.map(0.5);
        let high = ColorScale::Coolwarm.map(1.0);
        // Low is blue, mid is neutral, high is red
        assert!(low.b > low.r);
        assert!(mid.r > 0.8 && mid.g > 0.8 && mid.b > 0.8);
        assert!(high.r > high.b);
    }

    #[test]
    fn test_all_named_scales_finite() {
        for scale in [
            ColorScale::Viridis,
            ColorScale::Plasma,
            ColorScale::Inferno,
            ColorScale::Magma,
            ColorScale::Heat,
            ColorScale::Coolwarm,
            ColorScale::Greys,
        ] {
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let c = scale.map(t);
                assert!(c.r.is_finite(), "{scale:?} r non-finite at {t}");
                assert!(c.g.is_finite(), "{scale:?} g non-finite at {t}");
                assert!(c.b.is_finite(), "{scale:?} b non-finite at {t}");
            }
        }
    }

    #[test]
    fn test_to_fn_returns_equivalent_result() {
        let f = ColorScale::Plasma.to_fn();
        for t in [0.0, 0.33, 0.67, 1.0] {
            let direct = ColorScale::Plasma.map(t);
            let via_fn = f(t);
            assert_eq!(direct.r, via_fn.r);
            assert_eq!(direct.g, via_fn.g);
            assert_eq!(direct.b, via_fn.b);
        }
    }

    #[test]
    fn test_custom_scale_clamping() {
        let scale = ColorScale::custom(|t| {
            D3Color::from_hex(0x123456).interpolate(&D3Color::from_hex(0xabcdef), t as f32)
        });
        let below = scale.map(-1.0);
        let above = scale.map(2.0);
        let at_zero = scale.map(0.0);
        let at_one = scale.map(1.0);
        assert_eq!(below.r, at_zero.r);
        assert_eq!(above.r, at_one.r);
    }

    #[test]
    fn test_clone_preserves_behavior() {
        let scale = ColorScale::Inferno;
        let cloned = scale.clone();
        assert_eq!(format!("{scale:?}"), format!("{:?}", cloned));
        let c1 = scale.map(0.5);
        let c2 = cloned.map(0.5);
        assert_eq!(c1.r, c2.r);
        assert_eq!(c1.g, c2.g);
        assert_eq!(c1.b, c2.b);
    }

    #[derive(Clone, Copy, Debug)]
    enum ColorVisionDeficiency {
        Protan,
        Deutan,
        Tritan,
    }

    fn simulate_cvd(color: D3Color, deficiency: ColorVisionDeficiency) -> [f64; 3] {
        let [r, g, b] = [f64::from(color.r), f64::from(color.g), f64::from(color.b)];
        let transformed = match deficiency {
            // Brettel-style linear approximations in sRGB space. These are
            // intentionally used only as a regression screen, not as a
            // perceptual substitute for a calibrated human study.
            ColorVisionDeficiency::Protan => [
                0.56667 * r + 0.43333 * g,
                0.55833 * r + 0.44167 * g,
                0.24167 * g + 0.75833 * b,
            ],
            ColorVisionDeficiency::Deutan => [
                0.625 * r + 0.375 * g,
                0.700 * r + 0.300 * g,
                0.300 * g + 0.700 * b,
            ],
            ColorVisionDeficiency::Tritan => [
                0.950 * r + 0.050 * g,
                0.43333 * g + 0.56667 * b,
                0.475 * g + 0.525 * b,
            ],
        };
        transformed.map(|channel| channel.clamp(0.0, 1.0))
    }

    fn color_distance(left: [f64; 3], right: [f64; 3]) -> f64 {
        left.into_iter()
            .zip(right)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn named_scales_remain_distinguishable_under_cvd_simulations() {
        let scales = [
            ("viridis", ColorScale::Viridis),
            ("plasma", ColorScale::Plasma),
            ("inferno", ColorScale::Inferno),
            ("magma", ColorScale::Magma),
            ("heat", ColorScale::Heat),
            ("coolwarm", ColorScale::Coolwarm),
            ("greys", ColorScale::Greys),
        ];
        let deficiencies = [
            ColorVisionDeficiency::Protan,
            ColorVisionDeficiency::Deutan,
            ColorVisionDeficiency::Tritan,
        ];
        let samples = [0.0, 0.25, 0.5, 0.75, 1.0];

        for (name, scale) in scales {
            for deficiency in deficiencies {
                let transformed: Vec<_> = samples
                    .into_iter()
                    .map(|t| simulate_cvd(scale.map(t), deficiency))
                    .collect();
                for pair in transformed.windows(2) {
                    assert!(
                        color_distance(pair[0], pair[1]) > 0.01,
                        "{name} collapsed adjacent samples under {deficiency:?}: {:?} -> {:?}",
                        pair[0],
                        pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn sample_lut_rgba_f32_samples_256_stops_and_preserves_colormap_index() {
        let custom = ColorScale::custom(|t| {
            D3Color::from_rgb_f32(t as f32, 0.25, 1.0 - t as f32)
        });
        assert_eq!(custom.to_colormap_index(), 0);
        assert_eq!(ColorScale::Turbo.to_colormap_index(), 8);

        let custom_lut = custom.sample_lut_rgba_f32();
        assert!((custom_lut[0][0] - 0.0).abs() < 1e-6);
        assert!((custom_lut[0][1] - 0.25).abs() < 1e-6);
        assert!((custom_lut[0][2] - 1.0).abs() < 1e-6);
        assert!((custom_lut[255][0] - 1.0).abs() < 1e-6);
        assert!((custom_lut[255][2] - 0.0).abs() < 1e-6);

        for scale in [ColorScale::Viridis, ColorScale::Turbo, ColorScale::Sinebow] {
            let lut = scale.sample_lut_rgba_f32();
            for rgba in lut {
                assert!(rgba.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)));
            }
        }
    }
}
