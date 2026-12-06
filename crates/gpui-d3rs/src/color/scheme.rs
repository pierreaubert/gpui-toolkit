//! Categorical color schemes

use super::D3Color;

/// A color scheme provides categorical colors for data visualization
///
/// # Example
///
/// ```
/// use d3rs::color::ColorScheme;
///
/// let scheme = ColorScheme::category10();
/// let color0 = scheme.color(0); // Blue
/// let color1 = scheme.color(1); // Orange
/// ```
#[derive(Debug, Clone)]
pub struct ColorScheme {
    colors: Vec<D3Color>,
}

impl ColorScheme {
    /// Create a custom color scheme from a vector of colors
    ///
    /// # Example
    ///
    /// ```
    /// use d3rs::color::{ColorScheme, D3Color};
    ///
    /// let scheme = ColorScheme::new(vec![
    ///     D3Color::rgb(255, 0, 0),
    ///     D3Color::rgb(0, 255, 0),
    ///     D3Color::rgb(0, 0, 255),
    /// ]);
    /// ```
    pub fn new(colors: Vec<D3Color>) -> Self {
        Self { colors }
    }

    /// D3 Category10 color scheme
    ///
    /// A popular 10-color categorical scheme suitable for most visualizations.
    ///
    /// # Example
    ///
    /// ```
    /// use d3rs::color::ColorScheme;
    ///
    /// let scheme = ColorScheme::category10();
    /// ```
    pub fn category10() -> Self {
        Self {
            colors: vec![
                D3Color::from_hex(0x1f77b4), // Blue
                D3Color::from_hex(0xff7f0e), // Orange
                D3Color::from_hex(0x2ca02c), // Green
                D3Color::from_hex(0xd62728), // Red
                D3Color::from_hex(0x9467bd), // Purple
                D3Color::from_hex(0x8c564b), // Brown
                D3Color::from_hex(0xe377c2), // Pink
                D3Color::from_hex(0x7f7f7f), // Gray
                D3Color::from_hex(0xbcbd22), // Yellow-green
                D3Color::from_hex(0x17becf), // Cyan
            ],
        }
    }

    /// Tableau10 color scheme
    ///
    /// A perceptually distinct 10-color scheme from Tableau.
    pub fn tableau10() -> Self {
        Self {
            colors: vec![
                D3Color::from_hex(0x4e79a7), // Blue
                D3Color::from_hex(0xf28e2b), // Orange
                D3Color::from_hex(0xe15759), // Red
                D3Color::from_hex(0x76b7b2), // Teal
                D3Color::from_hex(0x59a14f), // Green
                D3Color::from_hex(0xedc948), // Yellow
                D3Color::from_hex(0xb07aa1), // Purple
                D3Color::from_hex(0xff9da7), // Pink
                D3Color::from_hex(0x9c755f), // Brown
                D3Color::from_hex(0xbab0ac), // Gray
            ],
        }
    }

    /// Pastel color scheme
    ///
    /// Soft, muted colors suitable for backgrounds or less prominent data.
    pub fn pastel() -> Self {
        Self {
            colors: vec![
                D3Color::from_hex(0xfbb4ae),
                D3Color::from_hex(0xb3cde3),
                D3Color::from_hex(0xccebc5),
                D3Color::from_hex(0xdecbe4),
                D3Color::from_hex(0xfed9a6),
                D3Color::from_hex(0xffffcc),
                D3Color::from_hex(0xe5d8bd),
                D3Color::from_hex(0xfddaec),
            ],
        }
    }

    /// Observable10 categorical scheme (`d3.schemeObservable10`).
    pub fn observable10() -> Self {
        Self::from_hex_slice(&[
            0x4269d0, 0xefb118, 0xff725c, 0x6cc5b0, 0x3ca951, 0xff8ab7, 0xa463f2, 0x97bbf5,
            0x9c6b4e, 0x9498a0,
        ])
    }

    /// `ColorBrewer` Set1 9-color categorical scheme (`d3.schemeSet1`).
    pub fn set1() -> Self {
        Self::from_hex_slice(&[
            0xe41a1c, 0x377eb8, 0x4daf4a, 0x984ea3, 0xff7f00, 0xffff33, 0xa65628, 0xf781bf,
            0x999999,
        ])
    }

    /// `ColorBrewer` Set2 8-color categorical scheme (`d3.schemeSet2`).
    pub fn set2() -> Self {
        Self::from_hex_slice(&[
            0x66c2a5, 0xfc8d62, 0x8da0cb, 0xe78ac3, 0xa6d854, 0xffd92f, 0xe5c494, 0xb3b3b3,
        ])
    }

    /// `ColorBrewer` Set3 12-color categorical scheme (`d3.schemeSet3`).
    pub fn set3() -> Self {
        Self::from_hex_slice(&[
            0x8dd3c7, 0xffffb3, 0xbebada, 0xfb8072, 0x80b1d3, 0xfdb462, 0xb3de69, 0xfccde5,
            0xd9d9d9, 0xbc80bd, 0xccebc5, 0xffed6f,
        ])
    }

    /// `ColorBrewer` Dark2 8-color categorical scheme (`d3.schemeDark2`).
    pub fn dark2() -> Self {
        Self::from_hex_slice(&[
            0x1b9e77, 0xd95f02, 0x7570b3, 0xe7298a, 0x66a61e, 0xe6ab02, 0xa6761d, 0x666666,
        ])
    }

    /// `ColorBrewer` Paired 12-color categorical scheme (`d3.schemePaired`).
    pub fn paired() -> Self {
        Self::from_hex_slice(&[
            0xa6cee3, 0x1f78b4, 0xb2df8a, 0x33a02c, 0xfb9a99, 0xe31a1c, 0xfdbf6f, 0xff7f00,
            0xcab2d6, 0x6a3d9a, 0xffff99, 0xb15928,
        ])
    }

    /// `ColorBrewer` Accent 8-color categorical scheme (`d3.schemeAccent`).
    pub fn accent() -> Self {
        Self::from_hex_slice(&[
            0x7fc97f, 0xbeaed4, 0xfdc086, 0xffff99, 0x386cb0, 0xf0027f, 0xbf5b17, 0x666666,
        ])
    }

    /// `ColorBrewer` Pastel1 9-color categorical scheme (`d3.schemePastel1`).
    pub fn pastel1() -> Self {
        Self::from_hex_slice(&[
            0xfbb4ae, 0xb3cde3, 0xccebc5, 0xdecbe4, 0xfed9a6, 0xffffcc, 0xe5d8bd, 0xfddaec,
            0xf2f2f2,
        ])
    }

    /// `ColorBrewer` Pastel2 8-color categorical scheme (`d3.schemePastel2`).
    pub fn pastel2() -> Self {
        Self::from_hex_slice(&[
            0xb3e2cd, 0xfdcdac, 0xcbd5e8, 0xf4cae4, 0xe6f5c9, 0xfff2ae, 0xf1e2cc, 0xcccccc,
        ])
    }

    fn from_hex_slice(hexes: &[u32]) -> Self {
        Self {
            colors: hexes.iter().copied().map(D3Color::from_hex).collect(),
        }
    }

    /// Get color by index (cycles through the scheme)
    ///
    /// # Example
    ///
    /// ```
    /// use d3rs::color::ColorScheme;
    ///
    /// let scheme = ColorScheme::category10();
    /// let color = scheme.color(0);  // First color
    /// let color_cycle = scheme.color(10); // Cycles back to first color
    /// ```
    pub fn color(&self, index: usize) -> D3Color {
        if self.colors.is_empty() {
            D3Color::rgb(0, 0, 0)
        } else {
            self.colors[index % self.colors.len()]
        }
    }

    /// Get the number of colors in the scheme
    pub fn len(&self) -> usize {
        self.colors.len()
    }

    /// Check if the scheme is empty
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// Get all colors in the scheme
    pub fn colors(&self) -> &[D3Color] {
        &self.colors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_category10_count() {
        let scheme = ColorScheme::category10();
        assert_eq!(scheme.len(), 10);
    }

    #[test]
    fn test_color_cycling() {
        let scheme = ColorScheme::category10();

        let color0 = scheme.color(0);
        let color10 = scheme.color(10);
        let color20 = scheme.color(20);

        // Should cycle back to the same color
        assert_eq!(color0, color10);
        assert_eq!(color0, color20);
    }

    #[test]
    fn test_custom_scheme() {
        let colors = vec![
            D3Color::rgb(255, 0, 0),
            D3Color::rgb(0, 255, 0),
            D3Color::rgb(0, 0, 255),
        ];

        let scheme = ColorScheme::new(colors);
        assert_eq!(scheme.len(), 3);

        let red = scheme.color(0);
        assert_eq!(red.r, 1.0);
    }

    #[test]
    fn test_tableau10() {
        let scheme = ColorScheme::tableau10();
        assert_eq!(scheme.len(), 10);
    }

    #[test]
    fn test_pastel() {
        let scheme = ColorScheme::pastel();
        assert_eq!(scheme.len(), 8);
    }
}
