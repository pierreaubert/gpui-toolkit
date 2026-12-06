use super::Path;
use super::point::Point;
use super::types::PathCommand;

/// Path builder for creating SVG-like paths (`d3.path()` / `d3.pathRound()`).
#[derive(Debug, Clone, Default)]
pub struct PathBuilder {
    pub(crate) commands: Vec<PathCommand>,
    pub(crate) current_point: Point,
    pub(crate) start_point: Point,
    pub(crate) precision: Option<u32>,
}

impl PathBuilder {
    /// Create a new path builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a path builder with rounded coordinate output (`d3.pathRound(digits)`).
    pub fn with_round(digits: u32) -> Self {
        Self::default().round(digits)
    }

    /// Round serialized SVG coordinates to `digits` decimal places (`d3.pathRound(digits)`).
    pub fn round(mut self, digits: u32) -> Self {
        self.precision = Some(digits.min(20));
        self
    }

    /// Move to a point without drawing.
    pub fn move_to(mut self, x: f64, y: f64) -> Self {
        self.commands.push(PathCommand::MoveTo { x, y });
        self.current_point = Point::new(x, y);
        self.start_point = self.current_point;
        self
    }

    /// Draw a line to a point.
    pub fn line_to(mut self, x: f64, y: f64) -> Self {
        self.commands.push(PathCommand::LineTo { x, y });
        self.current_point = Point::new(x, y);
        self
    }

    /// Draw a horizontal line.
    pub fn horizontal_line_to(mut self, x: f64) -> Self {
        self.commands.push(PathCommand::HorizontalLineTo { x });
        self.current_point.x = x;
        self
    }

    /// Draw a vertical line.
    pub fn vertical_line_to(mut self, y: f64) -> Self {
        self.commands.push(PathCommand::VerticalLineTo { y });
        self.current_point.y = y;
        self
    }

    /// Close the current path.
    pub fn close_path(mut self) -> Self {
        self.commands.push(PathCommand::ClosePath);
        self.current_point = self.start_point;
        self
    }

    /// Draw a quadratic Bezier curve.
    pub fn quadratic_curve_to(mut self, x1: f64, y1: f64, x: f64, y: f64) -> Self {
        self.commands
            .push(PathCommand::QuadraticCurveTo { x1, y1, x, y });
        self.current_point = Point::new(x, y);
        self
    }

    /// Draw a cubic Bezier curve.
    pub fn cubic_curve_to(mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) -> Self {
        self.commands.push(PathCommand::CubicCurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        });
        self.current_point = Point::new(x, y);
        self
    }

    /// Draw a tangent circular arc between `(current_point -> (x1, y1))` and `((x1, y1) -> (x2, y2))`
    /// with the given `radius` (`d3.path().arcTo(x1, y1, x2, y2, radius)` / `Canvas2D` `arcTo`).
    pub fn arc_to(mut self, x1: f64, y1: f64, x2: f64, y2: f64, radius: f64) -> Self {
        if self.commands.is_empty() {
            return self.move_to(x1, y1);
        }

        let r = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            0.0
        };

        let x0 = self.current_point.x;
        let y0 = self.current_point.y;
        let x21 = x2 - x1;
        let y21 = y2 - y1;
        let x01 = x0 - x1;
        let y01 = y0 - y1;
        let l01_2 = x01 * x01 + y01 * y01;

        // Coincident `(x0, y0) == (x1, y1)`: no-op.
        if l01_2 <= 1e-12 {
            return self;
        }

        let cross = y01 * x21 - x01 * y21;
        let l21_2 = x21 * x21 + y21 * y21;
        // Collinear rays, coincident `(x1, y1) == (x2, y2)`, or zero radius -> straight segment to `(x1, y1)`.
        if cross.abs() <= 1e-12 || r == 0.0 || l21_2 <= 1e-12 {
            return self.line_to(x1, y1);
        }

        let x20 = x2 - x0;
        let y20 = y2 - y0;
        let l20_2 = x20 * x20 + y20 * y20;
        let l01 = l01_2.sqrt();
        let l21 = l21_2.sqrt();

        let cos_theta = ((l21_2 + l01_2 - l20_2) / (2.0 * l21 * l01)).clamp(-1.0, 1.0);
        let cot_half = ((1.0 + cos_theta) / (1.0 - cos_theta).max(1e-24)).sqrt();
        let tangent_dist = r * cot_half;

        let t01 = tangent_dist / l01;
        let t21 = tangent_dist / l21;
        let xt0 = x1 + t01 * x01;
        let yt0 = y1 + t01 * y01;
        let xt1 = x1 + t21 * x21;
        let yt1 = y1 + t21 * y21;

        if (xt0 - x0).hypot(yt0 - y0) > 1e-6 {
            self = self.line_to(xt0, yt0);
        }

        // Circle center along angle bisector at distance `hypot(r, tangent_dist)` from `(x1, y1)`.
        let ux0 = x01 / l01;
        let uy0 = y01 / l01;
        let ux2 = x21 / l21;
        let uy2 = y21 / l21;
        let bx = ux0 + ux2;
        let by = uy0 + uy2;
        let bl = bx.hypot(by);
        if bl <= 1e-12 {
            return self.line_to(x1, y1);
        }
        let center_dist = r.hypot(tangent_dist);
        let cx = x1 + (bx / bl) * center_dist;
        let cy = y1 + (by / bl) * center_dist;

        let start_angle = (yt0 - cy).atan2(xt0 - cx);
        let end_angle = (yt1 - cy).atan2(xt1 - cx);
        let anticlockwise = cross < 0.0;

        self.arc(cx, cy, r, start_angle, end_angle, anticlockwise)
    }

    /// Draw an arc (Canvas-style).
    pub fn arc(
        mut self,
        x: f64,
        y: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        anticlockwise: bool,
    ) -> Self {
        self.commands.push(PathCommand::Arc {
            x,
            y,
            radius,
            start_angle,
            end_angle,
            anticlockwise,
        });

        self.current_point = Point::new(x + radius * end_angle.cos(), y + radius * end_angle.sin());
        self
    }

    /// Draw an elliptical arc (SVG-style).
    #[allow(
        clippy::too_many_arguments,
        reason = "SVG elliptical arc API is defined by seven arc parameters"
    )]
    pub fn elliptical_arc(
        mut self,
        rx: f64,
        ry: f64,
        x_axis_rotation: f64,
        large_arc: bool,
        sweep: bool,
        x: f64,
        y: f64,
    ) -> Self {
        self.commands.push(PathCommand::EllipticalArc {
            rx,
            ry,
            x_axis_rotation,
            large_arc,
            sweep,
            x,
            y,
        });
        self.current_point = Point::new(x, y);
        self
    }

    /// Draw a rectangle.
    pub fn rect(mut self, x: f64, y: f64, width: f64, height: f64) -> Self {
        self.commands.push(PathCommand::Rect {
            x,
            y,
            width,
            height,
        });
        self.current_point = Point::new(x, y);
        self
    }

    /// Build the path.
    pub fn build(self) -> Path {
        Path {
            commands: self.commands,
            precision: self.precision,
        }
    }

    /// Get current point.
    pub fn current_point(&self) -> Point {
        self.current_point
    }
}
