//! Kernel density estimation for 2D point clouds
//!
//! Provides density estimation using kernel functions.

use super::marching_squares::{Contour, ContourGenerator};
use std::f64::consts::PI;

/// Recoverable density-estimator configuration error.
#[derive(Debug, Clone, PartialEq)]
pub struct DensityError {
    pub message: String,
}

impl DensityError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for DensityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DensityError {}

/// Gaussian kernel function.
///
/// # Example
///
/// ```
/// use d3rs::contour::gaussian_kernel;
///
/// let k = gaussian_kernel(0.0, 1.0);
/// assert!((k - 0.3989422804014327).abs() < 0.0001);
/// ```
/// Maximum density-estimation grid cells (1024 x 1024). Estimation
/// allocates several f64 buffers of this size (padded fast paths up
/// to 9x), so unbounded dimensions from spec input are an allocation
/// denial-of-service; [`DensityEstimator::validate`] rejects more.
pub const MAX_DENSITY_CELLS: usize = 1 << 20;

pub fn gaussian_kernel(x: f64, bandwidth: f64) -> f64 {
    if !bandwidth.is_finite() || bandwidth <= 0.0 {
        return 0.0;
    }
    let t = x / bandwidth;
    (-(t * t) / 2.0).exp() / (bandwidth * (2.0 * PI).sqrt())
}

/// Epanechnikov kernel function.
pub fn epanechnikov_kernel(x: f64, bandwidth: f64) -> f64 {
    if !bandwidth.is_finite() || bandwidth <= 0.0 {
        return 0.0;
    }
    let t = x / bandwidth;
    if t.abs() <= 1.0 {
        0.75 * (1.0 - t * t) / bandwidth
    } else {
        0.0
    }
}

/// 2D density estimator using kernel density estimation.
///
/// # Example
///
/// ```
/// use d3rs::contour::DensityEstimator;
///
/// let points = vec![
///     (0.5, 0.5),
///     (0.6, 0.4),
///     (0.4, 0.6),
/// ];
///
/// let estimator = DensityEstimator::new()
///     .bandwidth(0.2)
///     .size(10, 10);
///
/// let grid = estimator.estimate(&points);
/// assert_eq!(grid.len(), 100);
/// ```
#[derive(Debug, Clone)]
pub struct DensityEstimator {
    /// Grid width
    width: usize,
    /// Grid height
    height: usize,
    /// X domain
    x0: f64,
    x1: f64,
    /// Y domain
    y0: f64,
    y1: f64,
    /// Bandwidth (sigma for Gaussian)
    bandwidth: f64,
    /// Kernel type
    kernel: KernelType,
}

/// Kernel type for density estimation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelType {
    /// Gaussian kernel
    Gaussian,
    /// Epanechnikov kernel
    Epanechnikov,
}

impl Default for DensityEstimator {
    fn default() -> Self {
        Self {
            width: 100,
            height: 100,
            x0: 0.0,
            x1: 1.0,
            y0: 0.0,
            y1: 1.0,
            bandwidth: 0.1,
            kernel: KernelType::Gaussian,
        }
    }
}

impl DensityEstimator {
    /// Create a new density estimator with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the grid size.
    pub fn size(mut self, width: usize, height: usize) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Set the x domain.
    pub fn x(mut self, x0: f64, x1: f64) -> Self {
        self.x0 = x0;
        self.x1 = x1;
        self
    }

    /// Set the y domain.
    pub fn y(mut self, y0: f64, y1: f64) -> Self {
        self.y0 = y0;
        self.y1 = y1;
        self
    }

    /// Set the bandwidth (smoothing parameter).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = bandwidth;
        self
    }

    /// Set the kernel type.
    pub fn kernel(mut self, kernel: KernelType) -> Self {
        self.kernel = kernel;
        self
    }

    /// Validate grid, domain, and bandwidth settings.
    pub fn validate(&self) -> Result<(), DensityError> {
        if self.width == 0 || self.height == 0 {
            return Err(DensityError::new(
                "density grid dimensions must be non-zero",
            ));
        }
        match self.width.checked_mul(self.height) {
            Some(cells) if cells <= MAX_DENSITY_CELLS => {}
            Some(cells) => {
                return Err(DensityError::new(format!(
                    "density grid {cells} cells exceeds limit {MAX_DENSITY_CELLS}"
                )));
            }
            None => {
                return Err(DensityError::new(
                    "density grid dimensions overflow cell count",
                ));
            }
        }
        if !self.bandwidth.is_finite() || self.bandwidth <= 0.0 {
            return Err(DensityError::new(
                "density bandwidth must be finite and positive",
            ));
        }
        if !(self.x0.is_finite()
            && self.x1.is_finite()
            && self.y0.is_finite()
            && self.y1.is_finite())
        {
            return Err(DensityError::new("density domains must be finite"));
        }
        if self.x0 >= self.x1 || self.y0 >= self.y1 {
            return Err(DensityError::new(
                "density domains must have positive extent",
            ));
        }
        Ok(())
    }

    /// Estimate density from a list of points, returning configuration errors.
    pub fn try_estimate(&self, points: &[(f64, f64)]) -> Result<Vec<f64>, DensityError> {
        self.validate()?;
        Ok(self.estimate_validated(points))
    }

    /// Estimate density from a list of (x, y) points.
    pub fn estimate(&self, points: &[(f64, f64)]) -> Vec<f64> {
        match self.try_estimate(points) {
            Ok(grid) => grid,
            // Capped: an invalid oversized config must not turn the
            // zero fallback into the allocation failure validation
            // exists to prevent.
            Err(_) => vec![0.0; self.width.saturating_mul(self.height).min(MAX_DENSITY_CELLS)],
        }
    }

    fn estimate_validated(&self, points: &[(f64, f64)]) -> Vec<f64> {
        let mut grid = vec![0.0; self.width * self.height];
        if points.is_empty() || self.width <= 1 || self.height <= 1 {
            return grid;
        }
        self.estimate_core(
            points.iter().map(|&(x, y)| (x, y, 1.0)),
            points.len(),
            &mut grid,
        );
        grid
    }

    /// Estimate density with weighted points, returning configuration errors.
    pub fn try_estimate_weighted(
        &self,
        points: &[(f64, f64, f64)],
    ) -> Result<Vec<f64>, DensityError> {
        self.validate()?;
        Ok(self.estimate_weighted_validated(points))
    }

    /// Estimate density with weighted points.
    pub fn estimate_weighted(&self, points: &[(f64, f64, f64)]) -> Vec<f64> {
        match self.try_estimate_weighted(points) {
            Ok(grid) => grid,
            Err(_) => vec![0.0; self.width.saturating_mul(self.height).min(MAX_DENSITY_CELLS)],
        }
    }

    fn estimate_weighted_validated(&self, points: &[(f64, f64, f64)]) -> Vec<f64> {
        let mut grid = vec![0.0; self.width * self.height];
        if points.is_empty() || self.width <= 1 || self.height <= 1 {
            return grid;
        }
        self.estimate_core(points.iter().copied(), points.len(), &mut grid);
        grid
    }

    /// Estimate 2D KDE density and extract Marching-Squares `Contour`s directly
    /// (`d3.contourDensity` parity).
    pub fn contours(&self, points: &[(f64, f64)], thresholds: &[f64]) -> Vec<Contour> {
        let grid = self.estimate(points);
        self.contours_from_grid(&grid, thresholds)
    }

    /// Estimate weighted 2D KDE density and extract Marching-Squares `Contour`s.
    pub fn contours_weighted(
        &self,
        points: &[(f64, f64, f64)],
        thresholds: &[f64],
    ) -> Vec<Contour> {
        let grid = self.estimate_weighted(points);
        self.contours_from_grid(&grid, thresholds)
    }

    /// Extract Marching-Squares `Contour`s from a pre-estimated density grid
    /// using this estimator's dimensions and `(x0..x1, y0..y1)` domain.
    pub fn contours_from_grid(&self, grid: &[f64], thresholds: &[f64]) -> Vec<Contour> {
        if self.width < 2
            || self.height < 2
            || self
                .width
                .checked_mul(self.height)
                .is_none_or(|cells| grid.len() < cells)
        {
            return thresholds.iter().map(|&t| Contour::new(t)).collect();
        }
        ContourGenerator::new(self.width, self.height)
            .x(self.x0, self.x1)
            .y(self.y0, self.y1)
            .contours(grid, thresholds)
    }

    fn estimate_core<I>(&self, points: I, hint_len: usize, grid: &mut [f64])
    where
        I: Iterator<Item = (f64, f64, f64)>,
    {
        let dx = (self.x1 - self.x0) / (self.width - 1) as f64;
        let dy = (self.y1 - self.y0) / (self.height - 1) as f64;
        let sigma_x = self.bandwidth / dx;
        let sigma_y = self.bandwidth / dy;

        // Fast O(N + W*H) path for Gaussian KDE when grid resolution resolves the kernel:
        // bilinear histogram binning into a padded buffer + 3-pass separable 1D fractional box blur.
        if self.kernel == KernelType::Gaussian
            && sigma_x >= 1.25
            && sigma_y >= 1.25
            && hint_len >= 8
        {
            let pad_x = (3.0 * sigma_x).ceil().min(64.0) as usize;
            let pad_y = (3.0 * sigma_y).ceil().min(64.0) as usize;
            let pw = self.width + 2 * pad_x;
            let ph = self.height + 2 * pad_y;
            let mut padded = vec![0.0_f64; pw * ph];
            let mut scratch = vec![0.0_f64; pw.max(ph)];
            let mut total_weight = 0.0_f64;

            let max_fx = (pw - 1) as f64;
            let max_fy = (ph - 1) as f64;
            for (px, py, weight) in points {
                if !(px.is_finite() && py.is_finite() && weight.is_finite()) || weight <= 0.0 {
                    continue;
                }
                total_weight += weight;
                let fx = (px - self.x0) / dx + pad_x as f64;
                let fy = (py - self.y0) / dy + pad_y as f64;
                if fx < 0.0 || fx > max_fx || fy < 0.0 || fy > max_fy {
                    continue;
                }
                let ix = (fx.floor() as usize).min(pw - 2);
                let iy = (fy.floor() as usize).min(ph - 2);
                let tx = (fx - ix as f64).clamp(0.0, 1.0);
                let ty = (fy - iy as f64).clamp(0.0, 1.0);

                let row0 = iy * pw + ix;
                let row1 = row0 + pw;
                padded[row0] += weight * (1.0 - tx) * (1.0 - ty);
                padded[row0 + 1] += weight * tx * (1.0 - ty);
                padded[row1] += weight * (1.0 - tx) * ty;
                padded[row1 + 1] += weight * tx * ty;
            }

            if total_weight <= 0.0 {
                return;
            }

            // Compensate for bilinear binning variance (~1/12..1/6) so total variance = sigma^2.
            let target_var_x = (sigma_x * sigma_x - 1.0 / 12.0).max(0.05);
            let target_var_y = (sigma_y * sigma_y - 1.0 / 12.0).max(0.05);

            for _ in 0..4 {
                blur_rows_zero_pad(&mut padded, pw, ph, target_var_x / 4.0, &mut scratch);
            }
            for _ in 0..4 {
                blur_cols_zero_pad(&mut padded, pw, ph, target_var_y / 4.0, &mut scratch);
            }

            let inv_norm = 1.0 / (total_weight * dx * dy);
            for y in 0..self.height {
                let src = (y + pad_y) * pw + pad_x;
                let dst = y * self.width;
                for x in 0..self.width {
                    grid[dst + x] = (padded[src + x] * inv_norm).max(0.0);
                }
            }
            return;
        }

        // Epanechnikov with a wide kernel: the exact path splats every
        // point over ~(2*sigma)^2 cells, which is O(N * W * H) once the
        // support covers the grid. Route those to the binned separable
        // prefix-sum evaluation (exact for binned positions, O(N + W*H)).
        if self.kernel == KernelType::Epanechnikov && sigma_x >= 8.0 && sigma_y >= 8.0 && hint_len >= 8
        {
            let exact_work =
                hint_len as f64 * (2.0 * sigma_x + 1.0) * (2.0 * sigma_y + 1.0);
            if exact_work > 64.0 * (self.width * self.height) as f64 {
                self.estimate_epanechnikov_fast(points, grid, dx, dy, sigma_x, sigma_y);
                return;
            }
        }

        // Exact separable kernel evaluation using true domain distances (px - cell_x),
        // with index range clamping so extreme coordinates never overflow `isize`.
        let support_mult = match self.kernel {
            KernelType::Gaussian => 4.0,
            KernelType::Epanechnikov => 1.0,
        };
        let rx_domain = support_mult * self.bandwidth;
        let ry_domain = support_mult * self.bandwidth;
        let mut kx_buf = Vec::new();
        let mut total_weight = 0.0_f64;

        for (px, py, weight) in points {
            if !(px.is_finite() && py.is_finite() && weight.is_finite()) || weight <= 0.0 {
                continue;
            }
            total_weight += weight;

            let min_gx_f = ((px - rx_domain - self.x0) / dx).ceil();
            let max_gx_f = ((px + rx_domain - self.x0) / dx).floor();
            let min_gy_f = ((py - ry_domain - self.y0) / dy).ceil();
            let max_gy_f = ((py + ry_domain - self.y0) / dy).floor();

            if max_gx_f < 0.0
                || min_gx_f >= self.width as f64
                || max_gy_f < 0.0
                || min_gy_f >= self.height as f64
            {
                continue;
            }

            let ix0 = (min_gx_f.max(0.0) as usize).min(self.width - 1);
            let ix1 = (max_gx_f.min((self.width - 1) as f64) as usize).min(self.width - 1);
            let iy0 = (min_gy_f.max(0.0) as usize).min(self.height - 1);
            let iy1 = (max_gy_f.min((self.height - 1) as f64) as usize).min(self.height - 1);
            if ix0 > ix1 || iy0 > iy1 {
                continue;
            }

            kx_buf.clear();
            kx_buf.reserve(ix1 - ix0 + 1);
            for gx in ix0..=ix1 {
                let cell_x = self.x0 + gx as f64 * dx;
                kx_buf.push(self.kernel_value(px - cell_x));
            }

            for gy in iy0..=iy1 {
                let cell_y = self.y0 + gy as f64 * dy;
                let wy = weight * self.kernel_value(py - cell_y);
                if wy == 0.0 {
                    continue;
                }
                let row = &mut grid[gy * self.width + ix0..=gy * self.width + ix1];
                for (dst, &kx) in row.iter_mut().zip(kx_buf.iter()) {
                    *dst += wy * kx;
                }
            }
        }

        if total_weight > 0.0 {
            let inv = 1.0 / total_weight;
            for val in grid.iter_mut() {
                *val *= inv;
            }
        }
    }

    /// Binned separable Epanechnikov evaluation for wide kernels.
    ///
    /// Points are bilinear-binned into a padded histogram (positions
    /// clamped to the padded extent so far-outside points keep their
    /// mass at the border instead of vanishing), then each axis is
    /// convolved in O(cells) via windowed prefix sums of the moments
    /// a, a*j, a*j^2: the kernel is quadratic on its support, so
    /// the quadratic kernel over its window expands into those three sums.
    /// Padding is capped at the grid extent per side, bounding the
    /// padded buffer at 9x the grid even for bandwidth >> domain.
    fn estimate_epanechnikov_fast<I>(
        &self,
        points: I,
        grid: &mut [f64],
        dx: f64,
        dy: f64,
        sigma_x: f64,
        sigma_y: f64,
    ) where
        I: Iterator<Item = (f64, f64, f64)>,
    {
        let pad_x = (sigma_x.ceil() as usize).min(self.width);
        let pad_y = (sigma_y.ceil() as usize).min(self.height);
        let pw = self.width + 2 * pad_x;
        let ph = self.height + 2 * pad_y;
        let mut padded = vec![0.0_f64; pw * ph];
        let mut total_weight = 0.0_f64;
        let max_fx = (pw - 1) as f64;
        let max_fy = (ph - 1) as f64;
        for (px, py, weight) in points {
            if !(px.is_finite() && py.is_finite() && weight.is_finite()) || weight <= 0.0 {
                continue;
            }
            total_weight += weight;
            let fx = ((px - self.x0) / dx + pad_x as f64).clamp(0.0, max_fx);
            let fy = ((py - self.y0) / dy + pad_y as f64).clamp(0.0, max_fy);
            let ix = (fx.floor() as usize).min(pw - 2);
            let iy = (fy.floor() as usize).min(ph - 2);
            let tx = (fx - ix as f64).clamp(0.0, 1.0);
            let ty = (fy - iy as f64).clamp(0.0, 1.0);
            let row0 = iy * pw + ix;
            let row1 = row0 + pw;
            padded[row0] += weight * (1.0 - tx) * (1.0 - ty);
            padded[row0 + 1] += weight * tx * (1.0 - ty);
            padded[row1] += weight * (1.0 - tx) * ty;
            padded[row1 + 1] += weight * tx * ty;
        }
        if total_weight <= 0.0 {
            return;
        }
        let factor = 0.75 / self.bandwidth;
        epanechnikov_rows(&mut padded, pw, ph, sigma_x, factor);
        epanechnikov_cols(&mut padded, pw, ph, sigma_y, factor);
        let inv = 1.0 / total_weight;
        for y in 0..self.height {
            let src = (y + pad_y) * pw + pad_x;
            let dst = y * self.width;
            for x in 0..self.width {
                grid[dst + x] = (padded[src + x] * inv).max(0.0);
            }
        }
    }

    /// Evaluate the kernel at a domain distance.
    fn kernel_value(&self, x: f64) -> f64 {
        match self.kernel {
            KernelType::Gaussian => gaussian_kernel(x, self.bandwidth),
            KernelType::Epanechnikov => epanechnikov_kernel(x, self.bandwidth),
        }
    }
}

/// One separable Epanechnikov pass over a contiguous 1D slice.
///
/// `out[g] = factor * sum_{|g-j| <= R} a[j] * (1 - ((g-j)/sigma)^2)`
/// with `R = floor(sigma)` (terms beyond sigma would be negative;
/// the term at exactly sigma is zero). Windowed prefix sums of
/// a, a*j, a*j^2 make this O(n) for any sigma.
fn epanechnikov_1d(a: &[f64], out: &mut [f64], sigma: f64, factor: f64, prefix: &mut [f64]) {
    let n = a.len();
    debug_assert_eq!(out.len(), n);
    debug_assert!(prefix.len() >= 3 * (n + 1));
    let (p0, rest) = prefix.split_at_mut(n + 1);
    let (p1, p2) = rest.split_at_mut(n + 1);
    p0[0] = 0.0;
    p1[0] = 0.0;
    p2[0] = 0.0;
    for (j, &value) in a.iter().enumerate() {
        let fj = j as f64;
        p0[j + 1] = p0[j] + value;
        p1[j + 1] = p1[j] + value * fj;
        p2[j + 1] = p2[j] + value * fj * fj;
    }
    let radius = sigma.floor() as usize;
    let inv_sigma2 = 1.0 / (sigma * sigma);
    for (g, cell) in out.iter_mut().enumerate() {
        let lo = g.saturating_sub(radius);
        let hi = (g + radius + 1).min(n);
        let s0 = p0[hi] - p0[lo];
        let s1 = p1[hi] - p1[lo];
        let s2 = p2[hi] - p2[lo];
        let fg = g as f64;
        let quad = fg * fg * s0 - 2.0 * fg * s1 + s2;
        *cell = factor * (s0 - quad * inv_sigma2).max(0.0);
    }
}

fn epanechnikov_rows(data: &mut [f64], width: usize, height: usize, sigma: f64, factor: f64) {
    let mut scratch = vec![0.0_f64; width];
    let mut prefix = vec![0.0_f64; 3 * (width + 1)];
    for y in 0..height {
        let row = &mut data[y * width..(y + 1) * width];
        scratch.copy_from_slice(row);
        epanechnikov_1d(&scratch, row, sigma, factor, &mut prefix);
    }
}

fn epanechnikov_cols(data: &mut [f64], width: usize, height: usize, sigma: f64, factor: f64) {
    let mut column = vec![0.0_f64; height];
    let mut evaluated = vec![0.0_f64; height];
    let mut prefix = vec![0.0_f64; 3 * (height + 1)];
    for x in 0..width {
        for (slot, y) in column.iter_mut().zip(0..height) {
            *slot = data[y * width + x];
        }
        epanechnikov_1d(&column, &mut evaluated, sigma, factor, &mut prefix);
        for (value, y) in evaluated.iter().zip(0..height) {
            data[y * width + x] = *value;
        }
    }
}

/// Compute integer core radius `r0` and fractional wing weight `alpha` whose
/// single-pass variance equals `pass_var`.
#[inline]
fn fractional_box_params(pass_var: f64) -> (usize, f64, f64) {
    let target_3 = 3.0 * pass_var.max(0.0);
    let r0_f = (((4.0 * target_3 + 1.0).sqrt() - 1.0) * 0.5).floor().max(0.0);
    let r0 = r0_f as usize;
    let base = (r0 * (r0 + 1)) as f64;
    let denom = 2.0 * (3.0 * ((r0 + 1) * (r0 + 1)) as f64 - target_3);
    let alpha = if denom > 1e-12 {
        (((2 * r0 + 1) as f64 * (target_3 - base)) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let inv_norm = 1.0 / ((2 * r0 + 1) as f64 + 2.0 * alpha);
    (r0, alpha, inv_norm)
}

fn blur_rows_zero_pad(
    data: &mut [f64],
    width: usize,
    height: usize,
    pass_var: f64,
    scratch: &mut [f64],
) {
    let (r0, alpha, inv_norm) = fractional_box_params(pass_var);
    if r0 == 0 && alpha <= 1e-12 {
        return;
    }
    let row_tmp = &mut scratch[..width];
    for y in 0..height {
        let row = &mut data[y * width..(y + 1) * width];
        row_tmp.copy_from_slice(row);
        // O(width) sliding core sum over [x - r0 ..= x + r0] with zero outside [0, width).
        let mut core_sum = 0.0_f64;
        for item in row_tmp.iter().take((r0 + 1).min(width)) {
            core_sum += *item;
        }
        for x in 0..width {
            let left_wing = if x > r0 { row_tmp[x - r0 - 1] } else { 0.0 };
            let right_wing = if x + r0 + 1 < width {
                row_tmp[x + r0 + 1]
            } else {
                0.0
            };
            row[x] = (core_sum + alpha * (left_wing + right_wing)) * inv_norm;
            // Slide core window from x to x + 1: drop `x - r0`, add `x + r0 + 1`.
            if x >= r0 {
                core_sum -= row_tmp[x - r0];
            }
            if x + r0 + 1 < width {
                core_sum += row_tmp[x + r0 + 1];
            }
        }
    }
}

fn blur_cols_zero_pad(
    data: &mut [f64],
    width: usize,
    height: usize,
    pass_var: f64,
    scratch: &mut [f64],
) {
    let (r0, alpha, inv_norm) = fractional_box_params(pass_var);
    if r0 == 0 && alpha <= 1e-12 {
        return;
    }
    let col_tmp = &mut scratch[..height];
    for x in 0..width {
        for (y, slot) in col_tmp.iter_mut().enumerate() {
            *slot = data[y * width + x];
        }
        let mut core_sum = 0.0_f64;
        for item in col_tmp.iter().take((r0 + 1).min(height)) {
            core_sum += *item;
        }
        for y in 0..height {
            let top_wing = if y > r0 { col_tmp[y - r0 - 1] } else { 0.0 };
            let bot_wing = if y + r0 + 1 < height {
                col_tmp[y + r0 + 1]
            } else {
                0.0
            };
            data[y * width + x] = (core_sum + alpha * (top_wing + bot_wing)) * inv_norm;
            if y >= r0 {
                core_sum -= col_tmp[y - r0];
            }
            if y + r0 + 1 < height {
                core_sum += col_tmp[y + r0 + 1];
            }
        }
    }
}

/// Simple 2D density estimation function.
///
/// # Example
///
/// ```
/// use d3rs::contour::density_2d;
///
/// let points = vec![
///     (0.5, 0.5),
///     (0.6, 0.4),
///     (0.4, 0.6),
/// ];
///
/// let (grid, width, height) = density_2d(&points, 10, 10, 0.2);
/// assert_eq!(grid.len(), 100);
/// assert_eq!(width, 10);
/// assert_eq!(height, 10);
/// ```
pub fn density_2d(
    points: &[(f64, f64)],
    width: usize,
    height: usize,
    bandwidth: f64,
) -> (Vec<f64>, usize, usize) {
    try_density_2d(points, width, height, bandwidth)
        .unwrap_or_else(|_| (vec![0.0; width.saturating_mul(height)], width, height))
}

/// Fallible 2D density estimation function with dimension/domain guards.
pub fn try_density_2d(
    points: &[(f64, f64)],
    width: usize,
    height: usize,
    bandwidth: f64,
) -> Result<(Vec<f64>, usize, usize), DensityError> {
    if points.is_empty() {
        return Ok((vec![0.0; width.saturating_mul(height)], width, height));
    }

    // Determine extent from points
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);

    for &(x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            return Err(DensityError::new("density points must be finite"));
        }
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }

    // Add some padding
    let padding = bandwidth * 3.0;
    x0 -= padding;
    x1 += padding;
    y0 -= padding;
    y1 += padding;

    if x0 >= x1 {
        x0 -= 0.5;
        x1 += 0.5;
    }
    if y0 >= y1 {
        y0 -= 0.5;
        y1 += 0.5;
    }

    let estimator = DensityEstimator::new()
        .size(width, height)
        .x(x0, x1)
        .y(y0, y1)
        .bandwidth(bandwidth);

    Ok((estimator.try_estimate(points)?, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epanechnikov_1d_matches_naive_window_sum() {
        let a: Vec<f64> = (0..40).map(|i| f64::from((i * 7 % 13) as i16) * 0.5).collect();
        let sigma = 6.4;
        let factor = 0.75 / 3.2;
        let mut out = vec![0.0; a.len()];
        let mut prefix = vec![0.0; 3 * (a.len() + 1)];
        epanechnikov_1d(&a, &mut out, sigma, factor, &mut prefix);
        for (g, &got) in out.iter().enumerate() {
            let mut want = 0.0;
            for (j, &value) in a.iter().enumerate() {
                let d = (g as f64 - j as f64) / sigma;
                if d.abs() < 1.0 {
                    want += value * (1.0 - d * d);
                }
            }
            want *= factor;
            assert!(
                (got - want).abs() < 1e-9 * want.max(1.0),
                "g={g}: got {got}, want {want}"
            );
        }
    }

    #[test]
    fn oversized_density_grids_are_rejected() {
        let over = DensityEstimator::new().size(4096, 4096);
        assert!(over.validate().is_err());
        let error = over.try_estimate(&[(0.5, 0.5)]).unwrap_err();
        assert!(error.to_string().contains("exceeds limit"), "{error}");
        // The infallible estimate stays allocation-safe.
        assert_eq!(over.estimate(&[(0.5, 0.5)]).len(), MAX_DENSITY_CELLS);
        // Overflowing dimensions are rejected, not wrapped.
        let huge = DensityEstimator::new().size(usize::MAX, 2);
        assert!(huge.validate().is_err());
        assert_eq!(huge.estimate(&[]).len(), MAX_DENSITY_CELLS);
        assert!(huge.contours(&[(0.5, 0.5)], &[0.1])[0].coordinates.is_empty());
        // At the cap is fine.
        DensityEstimator::new().size(1024, 1024).validate().unwrap();
    }

    #[test]
    fn epanechnikov_fast_path_matches_exact_on_repeated_points() {
        // 48x48 grid over [0,47]^2 (dx = dy = 1), bandwidth 12 (sigma
        // 12 cells). 200 points stay on the exact path; the same points
        // repeated 10x cross the work threshold into the fast path and
        // must produce the same normalized density within binning error.
        let estimator = DensityEstimator::new()
            .size(48, 48)
            .x(0.0, 47.0)
            .y(0.0, 47.0)
            .bandwidth(12.0)
            .kernel(KernelType::Epanechnikov);
        let base: Vec<(f64, f64)> = (0..200u32)
            .map(|i| {
                let h = i.wrapping_mul(2_654_435_761);
                let x = f64::from(h % 4600) / 100.0 + 0.5;
                let y = f64::from((h >> 8) % 4600) / 100.0 + 0.5;
                (x, y)
            })
            .collect();
        let exact = estimator.estimate(&base);
        let repeated: Vec<(f64, f64)> = base.iter().copied().cycle().take(2000).collect();
        let fast = estimator.estimate(&repeated);
        let peak = exact.iter().copied().fold(0.0_f64, f64::max);
        assert!(peak > 0.0);
        let worst = exact
            .iter()
            .zip(&fast)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f64, f64::max);
        assert!(
            worst < 0.02 * peak,
            "fast/exact worst diff {worst} vs peak {peak}"
        );
    }

    #[test]
    fn test_gaussian_kernel() {
        let k = gaussian_kernel(0.0, 1.0);
        assert!((k - 0.3989422804014327).abs() < 0.0001);
    }

    #[test]
    fn test_epanechnikov_kernel() {
        let k = epanechnikov_kernel(0.0, 1.0);
        assert!((k - 0.75).abs() < 0.0001);

        // Outside support should be zero
        assert_eq!(epanechnikov_kernel(1.5, 1.0), 0.0);
    }

    #[test]
    fn test_density_estimator() {
        let points = vec![(0.5, 0.5), (0.6, 0.4), (0.4, 0.6)];

        let estimator = DensityEstimator::new().bandwidth(0.2).size(10, 10);

        let grid = estimator.estimate(&points);
        assert_eq!(grid.len(), 100);

        // Maximum should be near center
        let max_idx = grid
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(i, _)| i)
            .unwrap();

        let max_x = max_idx % 10;
        let max_y = max_idx / 10;
        assert!((3..=6).contains(&max_x));
        assert!((3..=6).contains(&max_y));
    }

    #[test]
    fn test_density_2d() {
        let points = vec![(0.0, 0.0), (1.0, 1.0)];
        let (grid, width, height) = density_2d(&points, 10, 10, 0.2);
        assert_eq!(grid.len(), width * height);
    }

    #[test]
    fn test_weighted_density() {
        let points = vec![(0.5, 0.5, 10.0), (0.0, 0.0, 1.0)];

        let estimator = DensityEstimator::new().bandwidth(0.2).size(10, 10);

        let grid = estimator.estimate_weighted(&points);
        assert_eq!(grid.len(), 100);
    }

    #[test]
    fn test_density_rejects_invalid_bandwidth() {
        let estimator = DensityEstimator::new().bandwidth(0.0).size(10, 10);
        estimator.try_estimate(&[(0.5, 0.5)]).unwrap_err();
        assert_eq!(estimator.estimate(&[(0.5, 0.5)]), vec![0.0; 100]);
    }

    #[test]
    fn test_try_density_2d_handles_flat_domains() {
        let (grid, width, height) = try_density_2d(&[(1.0, 1.0), (1.0, 1.0)], 8, 8, 0.2).unwrap();
        assert_eq!(grid.len(), width * height);
        assert!(grid.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn test_density_single_dimension() {
        let points = vec![(0.5, 0.5)];
        let estimator = DensityEstimator::new().bandwidth(0.2).size(1, 1);
        let grid = estimator.estimate(&points);
        assert_eq!(grid.len(), 1);
        assert_eq!(grid[0], 0.0);
    }

    #[test]
    fn test_density_bandwidth_independent_of_grid_resolution_and_contours() {
        let pts = vec![(0.5, 0.5); 20];
        let g21 = DensityEstimator::new().bandwidth(0.2).size(21, 21).estimate(&pts);
        let g101 = DensityEstimator::new().bandwidth(0.2).size(101, 101).estimate(&pts);
        let center_21 = g21[10 * 21 + 10];
        let center_101 = g101[50 * 101 + 50];
        let exact_peak = 1.0 / (2.0 * PI * 0.2 * 0.2);
        assert!(
            (center_21 - exact_peak).abs() / exact_peak < 0.08,
            "21x21 center {center_21} vs {exact_peak}"
        );
        assert!(
            (center_101 - exact_peak).abs() / exact_peak < 0.08,
            "101x101 center {center_101} vs {exact_peak}"
        );
        let contours = DensityEstimator::new()
            .bandwidth(0.2)
            .size(31, 31)
            .contours(&pts, &[1.0, 2.0]);
        assert_eq!(contours.len(), 2);
        assert!(!contours[0].coordinates.is_empty());
    }
}
