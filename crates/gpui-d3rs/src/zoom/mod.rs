//! Zoom module for chart zoom state management (d3-zoom inspired)
//!
//! This module provides zoom state management for interactive charts,
//! tracking domain bounds for X and Y axes with support for zoom history.
//!
//! # Features
//!
//! - **Domain Zoom**: Zoom to specific domain ranges (e.g., from brush selection)
//! - **Zoom History**: Track zoom stack for reset functionality
//! - **Log Scale Support**: Properly clamps domains for log scales
//! - **Double-click Reset**: Restore original view
//!
//! # Example
//!
//! ```rust,no_run
//! use d3rs::zoom::ZoomState;
//!
//! let mut zoom = ZoomState::new(20.0, 20000.0, -40.0, 10.0);
//!
//! // Zoom to a specific region
//! zoom.zoom_to(100.0, 5000.0, -20.0, 5.0);
//!
//! // Check if zoomed
//! assert!(zoom.is_zoomed());
//!
//! // Reset to original view
//! zoom.reset();
//! assert!(!zoom.is_zoomed());
//! ```

use std::fmt;

use crate::scale::{LinearScale, LogScale, Scale};

/// 2D affine pan-zoom transform `(k, x, y)` matching `d3.ZoomTransform` (`point' = point * k + (x, y)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomTransform {
    /// Scale factor (`1.0` = identity)
    pub k: f64,
    /// Horizontal translation in screen pixels
    pub x: f64,
    /// Vertical translation in screen pixels
    pub y: f64,
}

impl Default for ZoomTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl fmt::Display for ZoomTransform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "translate({},{}) scale({})", self.x, self.y, self.k)
    }
}

impl ZoomTransform {
    /// Identity transform (`k = 1, x = 0, y = 0`, `d3.zoomIdentity`).
    pub const IDENTITY: Self = Self {
        k: 1.0,
        x: 0.0,
        y: 0.0,
    };

    /// Create a transform with scale `k` and translation `(x, y)`.
    pub const fn new(k: f64, x: f64, y: f64) -> Self {
        Self { k, x, y }
    }

    /// Return a new transform translated by `(dx, dy)` in pre-scaled coordinates (`d3.ZoomTransform.translate`).
    pub fn translate(self, dx: f64, dy: f64) -> Self {
        Self {
            k: self.k,
            x: self.x + self.k * dx,
            y: self.y + self.k * dy,
        }
    }

    /// Translate by `(dx, dy)` in local coordinates (`zoom.translateBy` helper).
    pub fn translate_by(self, dx: f64, dy: f64) -> Self {
        self.translate(dx, dy)
    }

    /// Return a new transform scaled by factor `k` (`d3.ZoomTransform.scale`).
    pub fn scale(self, k: f64) -> Self {
        Self {
            k: self.k * k,
            x: self.x,
            y: self.y,
        }
    }

    /// Scale by factor `k` around an optional screen-space focal `center` (`zoom.scaleBy`).
    pub fn scale_by(self, k: f64, center: Option<(f64, f64)>) -> Self {
        match center {
            None => self.scale(k),
            Some((cx, cy)) => {
                let (px, py) = self.invert((cx, cy));
                let k_new = self.k * k;
                Self {
                    k: k_new,
                    x: cx - px * k_new,
                    y: cy - py * k_new,
                }
            }
        }
    }

    /// Apply this transform to `(x, y)` (`[x * k + tx, y * k + ty]`).
    pub fn apply(&self, point: (f64, f64)) -> (f64, f64) {
        (self.apply_x(point.0), self.apply_y(point.1))
    }

    /// Apply this transform to `x`.
    pub fn apply_x(&self, x: f64) -> f64 {
        x * self.k + self.x
    }

    /// Apply this transform to `y`.
    pub fn apply_y(&self, y: f64) -> f64 {
        y * self.k + self.y
    }

    /// Invert a screen-space point `(x, y)` back to untransformed coordinates.
    pub fn invert(&self, point: (f64, f64)) -> (f64, f64) {
        (self.invert_x(point.0), self.invert_y(point.1))
    }

    /// Invert screen-space `x`.
    pub fn invert_x(&self, x: f64) -> f64 {
        (x - self.x) / self.k
    }

    /// Invert screen-space `y`.
    pub fn invert_y(&self, y: f64) -> f64 {
        (y - self.y) / self.k
    }

    /// Return a copy of `scale` whose domain is transformed along X (`transform.rescaleX`).
    pub fn rescale_x(&self, scale: &LinearScale) -> LinearScale {
        let (r0, r1) = scale.range();
        let d0 = scale.invert(self.invert_x(r0)).unwrap_or(scale.domain().0);
        let d1 = scale.invert(self.invert_x(r1)).unwrap_or(scale.domain().1);
        scale.copy().domain(d0, d1)
    }

    /// Return a copy of `scale` whose domain is transformed along Y (`transform.rescaleY`).
    pub fn rescale_y(&self, scale: &LinearScale) -> LinearScale {
        let (r0, r1) = scale.range();
        let d0 = scale.invert(self.invert_y(r0)).unwrap_or(scale.domain().0);
        let d1 = scale.invert(self.invert_y(r1)).unwrap_or(scale.domain().1);
        scale.copy().domain(d0, d1)
    }

    /// Return a copy of logarithmic `scale` whose domain is transformed along X.
    pub fn rescale_log_x(&self, scale: &LogScale) -> LogScale {
        let (r0, r1) = scale.range();
        let d0 = scale.invert(self.invert_x(r0)).unwrap_or(scale.domain().0);
        let d1 = scale.invert(self.invert_x(r1)).unwrap_or(scale.domain().1);
        (*scale).domain(d0, d1)
    }

    /// Return a copy of logarithmic `scale` whose domain is transformed along Y.
    pub fn rescale_log_y(&self, scale: &LogScale) -> LogScale {
        let (r0, r1) = scale.range();
        let d0 = scale.invert(self.invert_y(r0)).unwrap_or(scale.domain().0);
        let d1 = scale.invert(self.invert_y(r1)).unwrap_or(scale.domain().1);
        (*scale).domain(d0, d1)
    }
}

/// Zoom state for a 2D chart
#[derive(Debug, Clone, PartialEq)]
pub struct ZoomState {
    /// Original X domain (min, max)
    original_x: (f64, f64),
    /// Original Y domain (min, max)
    original_y: (f64, f64),
    /// Current X domain (min, max)
    current_x: (f64, f64),
    /// Current Y domain (min, max)
    current_y: (f64, f64),
    /// Zoom history stack (for nested zooming)
    history: Vec<((f64, f64), (f64, f64))>,
    /// Whether X-axis is logarithmic
    x_is_log: bool,
    /// Whether Y-axis is logarithmic
    y_is_log: bool,
}

impl ZoomState {
    /// Create a new zoom state with the given original domain bounds
    pub fn new(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> Self {
        Self {
            original_x: (x_min, x_max),
            original_y: (y_min, y_max),
            current_x: (x_min, x_max),
            current_y: (y_min, y_max),
            history: Vec::new(),
            x_is_log: false,
            y_is_log: false,
        }
    }

    /// Set whether X-axis is logarithmic (for proper clamping)
    pub fn with_log_x(mut self, is_log: bool) -> Self {
        self.x_is_log = is_log;
        self
    }

    /// Set whether Y-axis is logarithmic (for proper clamping)
    pub fn with_log_y(mut self, is_log: bool) -> Self {
        self.y_is_log = is_log;
        self
    }

    /// Zoom to a specific domain region
    ///
    /// The domain values are clamped to the original bounds and
    /// validated for log scales (must be positive).
    pub fn zoom_to(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        // Save current state to history
        self.history.push((self.current_x, self.current_y));

        // Clamp to original bounds
        let new_x_min = x_min.max(self.original_x.0);
        let new_x_max = x_max.min(self.original_x.1);
        let new_y_min = y_min.max(self.original_y.0);
        let new_y_max = y_max.min(self.original_y.1);

        // For log scales, ensure positive values
        let (new_x_min, new_x_max) = if self.x_is_log {
            (new_x_min.max(1e-10), new_x_max.max(1e-10))
        } else {
            (new_x_min, new_x_max)
        };

        let (new_y_min, new_y_max) = if self.y_is_log {
            (new_y_min.max(1e-10), new_y_max.max(1e-10))
        } else {
            (new_y_min, new_y_max)
        };

        // Ensure min < max
        if new_x_min < new_x_max && new_y_min < new_y_max {
            self.current_x = (new_x_min, new_x_max);
            self.current_y = (new_y_min, new_y_max);
        }
    }

    /// Update the visible viewport without adding a history entry.
    ///
    /// High-frequency pointer navigation uses this path so camera frames do
    /// not grow the zoom history or allocate. Explicit box-zoom and keyboard
    /// zoom continue to use [`Self::zoom_to`] and remain undoable.
    pub fn set_viewport(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        let new_x_min = x_min.max(self.original_x.0);
        let new_x_max = x_max.min(self.original_x.1);
        let new_y_min = y_min.max(self.original_y.0);
        let new_y_max = y_max.min(self.original_y.1);
        let (new_x_min, new_x_max) = if self.x_is_log {
            (new_x_min.max(1e-10), new_x_max.max(1e-10))
        } else {
            (new_x_min, new_x_max)
        };
        let (new_y_min, new_y_max) = if self.y_is_log {
            (new_y_min.max(1e-10), new_y_max.max(1e-10))
        } else {
            (new_y_min, new_y_max)
        };
        if new_x_min < new_x_max && new_y_min < new_y_max {
            self.current_x = (new_x_min, new_x_max);
            self.current_y = (new_y_min, new_y_max);
        }
    }

    /// Reset to original view (clears all zoom history)
    pub fn reset(&mut self) {
        self.current_x = self.original_x;
        self.current_y = self.original_y;
        self.history.clear();
    }

    /// Zoom back one level in history
    pub fn zoom_back(&mut self) -> bool {
        if let Some((x, y)) = self.history.pop() {
            self.current_x = x;
            self.current_y = y;
            true
        } else {
            false
        }
    }

    /// Check if currently zoomed (different from original view)
    pub fn is_zoomed(&self) -> bool {
        self.current_x != self.original_x || self.current_y != self.original_y
    }

    /// Get current X domain
    pub fn x_domain(&self) -> (f64, f64) {
        self.current_x
    }

    /// Get current Y domain
    pub fn y_domain(&self) -> (f64, f64) {
        self.current_y
    }

    /// Get original X domain
    pub fn original_x_domain(&self) -> (f64, f64) {
        self.original_x
    }

    /// Get original Y domain
    pub fn original_y_domain(&self) -> (f64, f64) {
        self.original_y
    }

    /// Get zoom level (depth of zoom history)
    /// Returns the number of times `zoom_to()` has been called
    pub fn zoom_level(&self) -> usize {
        self.history.len()
    }

    /// Update original bounds (e.g., when data changes)
    pub fn set_original(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        self.original_x = (x_min, x_max);
        self.original_y = (y_min, y_max);
        // Reset to new bounds
        self.reset();
    }
}

impl Default for ZoomState {
    fn default() -> Self {
        Self::new(0.0, 1.0, 0.0, 1.0)
    }
}

/// Zoom configuration
#[derive(Debug, Clone)]
pub struct ZoomConfig {
    /// Enable X-axis zooming
    pub zoom_x: bool,
    /// Enable Y-axis zooming
    pub zoom_y: bool,
    /// Minimum zoom extent as fraction of original (e.g., 0.01 = 1%)
    pub min_extent: f64,
    /// Maximum zoom extent as fraction of original (e.g., 10.0 = 1000%)
    pub max_extent: f64,
}

impl Default for ZoomConfig {
    fn default() -> Self {
        Self {
            zoom_x: true,
            zoom_y: true,
            min_extent: 0.001,
            max_extent: 100.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_zoom_state_creation() {
        let zoom = ZoomState::new(0.0, 100.0, -10.0, 10.0);
        assert_eq!(zoom.x_domain(), (0.0, 100.0));
        assert_eq!(zoom.y_domain(), (-10.0, 10.0));
        assert!(!zoom.is_zoomed());
    }

    #[test]
    fn test_zoom_to() {
        let mut zoom = ZoomState::new(0.0, 100.0, -10.0, 10.0);
        zoom.zoom_to(25.0, 75.0, -5.0, 5.0);

        assert!(zoom.is_zoomed());
        assert_eq!(zoom.x_domain(), (25.0, 75.0));
        assert_eq!(zoom.y_domain(), (-5.0, 5.0));
    }

    #[test]
    fn test_zoom_clamping() {
        let mut zoom = ZoomState::new(0.0, 100.0, -10.0, 10.0);
        // Try to zoom outside original bounds
        zoom.zoom_to(-50.0, 150.0, -20.0, 20.0);

        // Should be clamped to original bounds
        assert_eq!(zoom.x_domain(), (0.0, 100.0));
        assert_eq!(zoom.y_domain(), (-10.0, 10.0));
    }

    #[test]
    fn test_zoom_reset() {
        let mut zoom = ZoomState::new(0.0, 100.0, -10.0, 10.0);
        zoom.zoom_to(25.0, 75.0, -5.0, 5.0);
        assert!(zoom.is_zoomed());

        zoom.reset();
        assert!(!zoom.is_zoomed());
        assert_eq!(zoom.x_domain(), (0.0, 100.0));
    }

    #[test]
    fn test_zoom_history() {
        let mut zoom = ZoomState::new(0.0, 100.0, -10.0, 10.0);

        // First zoom
        zoom.zoom_to(25.0, 75.0, -5.0, 5.0);
        assert_eq!(zoom.zoom_level(), 1);

        // Second zoom (nested)
        zoom.zoom_to(40.0, 60.0, -2.0, 2.0);
        assert_eq!(zoom.zoom_level(), 2);

        // Go back one level
        assert!(zoom.zoom_back());
        assert_eq!(zoom.x_domain(), (25.0, 75.0));
        assert_eq!(zoom.zoom_level(), 1);

        // Go back to original
        assert!(zoom.zoom_back());
        assert_eq!(zoom.x_domain(), (0.0, 100.0));
        assert!(!zoom.is_zoomed());
    }

    #[test]
    fn test_log_scale_clamping() {
        let mut zoom = ZoomState::new(20.0, 20000.0, 0.0, 100.0).with_log_x(true);

        // Try to zoom to negative X values (invalid for log scale)
        zoom.zoom_to(-10.0, 1000.0, 0.0, 50.0);

        // X min should be clamped to positive value (original min)
        assert!(zoom.x_domain().0 >= 20.0);
        assert_eq!(zoom.x_domain().1, 1000.0);
    }

    #[test]
    fn test_zoom_transform_apply_invert_rescale() {
        let t = ZoomTransform::IDENTITY
            .translate(50.0, -20.0)
            .scale_by(2.0, Some((100.0, 100.0)));
        let p = (37.5, 82.0);
        let screen = t.apply(p);
        let back = t.invert(screen);
        assert!((back.0 - p.0).abs() < 1e-9);
        assert!((back.1 - p.1).abs() < 1e-9);
        // Focal point (100, 100) stays at (100, 100) relative to pre-scale_by mapping
        let pre = ZoomTransform::IDENTITY.translate(50.0, -20.0);
        assert!((t.invert((100.0, 100.0)).0 - pre.invert((100.0, 100.0)).0).abs() < 1e-9);

        let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 500.0);
        let zoomed_x = ZoomTransform::new(2.0, -250.0, 0.0).rescale_x(&x_scale);
        assert!((Scale::domain(&zoomed_x).0 - 25.0).abs() < 1e-9);
        assert!((Scale::domain(&zoomed_x).1 - 75.0).abs() < 1e-9);
        assert_eq!(ZoomTransform::IDENTITY.to_string(), "translate(0,0) scale(1)");
    }
}
