use std::sync::Arc;

/// Data for a heatmap (2D grid of values)
#[derive(Clone)]
pub struct HeatmapData {
    /// X coordinates (column positions)
    pub x_values: Vec<f64>,
    /// Y coordinates (row positions)
    pub y_values: Vec<f64>,
    /// Values in row-major order: values[y * width + x].
    ///
    /// Held as `Arc<[f64]>` so large grids can be shared into the
    /// renderer without copying (A1): `Arc<[f64]>` derefs to `[f64]`,
    /// so slice reads, indexing, and `.iter()` work directly, and `new`
    /// accepts any owned buffer — an already shared `Arc<[f64]>` is
    /// stored as-is instead of being copied.
    pub values: Arc<[f64]>,
    /// Number of columns
    pub width: usize,
    /// Number of rows
    pub height: usize,
}

impl HeatmapData {
    /// Create heatmap data from a 2D grid.
    ///
    /// `values` accepts any owned buffer (`Vec<f64>`, `Arc<[f64]>`, …);
    /// passing a shared `Arc<[f64]>` stores it without copying.
    pub fn new(x_values: Vec<f64>, y_values: Vec<f64>, values: impl Into<Arc<[f64]>>) -> Self {
        let width = x_values.len();
        let height = y_values.len();
        Self {
            x_values,
            y_values,
            values: values.into(),
            width,
            height,
        }
    }

    /// Get value at grid position
    pub fn get(&self, x: usize, y: usize) -> Option<f64> {
        (x < self.width && y < self.height).then(|| self.values[y * self.width + x])
    }
}