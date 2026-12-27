//! Path building utilities
//!
//! Provides an SVG-like path builder and SVG path parser for creating and inspecting shapes.

use std::f64::consts::{PI, TAU};
use std::fmt;
use std::str::FromStr;

mod flatten;
mod path_builder;
mod point;
#[cfg(test)]
mod tests;
mod types;

pub use path_builder::*;
pub use point::*;
pub use types::*;

use flatten::elliptical_arc_center;
use flatten::flatten_arc;
use flatten::flatten_cubic;
use flatten::flatten_elliptical_arc;
use flatten::flatten_quadratic;
use flatten::sanitize_tolerance;

/// Error returned when parsing an SVG path data string via [`Path::from_svg_path`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathParseError {
    pub message: String,
    pub offset: usize,
}

impl fmt::Display for PathParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SVG path parse error at byte {}: {}",
            self.offset, self.message
        )
    }
}

impl std::error::Error for PathParseError {}

/// A path consisting of drawing commands.
#[derive(Debug, Clone, Default)]
pub struct Path {
    pub(crate) commands: Vec<PathCommand>,
    pub(crate) precision: Option<u32>,
}

impl Path {
    /// Create a new empty path.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure decimal rounding precision for SVG serialization (`d3.pathRound(digits)`).
    pub fn round(mut self, digits: u32) -> Self {
        self.precision = Some(digits.min(20));
        self
    }

    /// Parse an SVG path `d` attribute string supporting `M/m`, `L/l`, `H/h`, `V/v`,
    /// `C/c`, `S/s`, `Q/q`, `T/t`, `A/a`, and `Z/z`.
    pub fn from_svg_path(d: &str) -> Result<Self, PathParseError> {
        parse_svg_path(d)
    }

    /// Get the commands in this path.
    pub fn commands(&self) -> &[PathCommand] {
        &self.commands
    }

    /// Check if the path is empty.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Get the bounding box of this path.
    ///
    /// Returns (`min_x`, `min_y`, `max_x`, `max_y`).
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        if self.commands.is_empty() {
            return None;
        }

        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut current = Point::default();
        let mut subpath_start = Point::default();

        for cmd in &self.commands {
            match *cmd {
                PathCommand::MoveTo { x, y } => {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    current = Point::new(x, y);
                    subpath_start = current;
                }
                PathCommand::LineTo { x, y } => {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    current = Point::new(x, y);
                }
                PathCommand::HorizontalLineTo { x } => {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(current.y);
                    max_y = max_y.max(current.y);
                    current.x = x;
                }
                PathCommand::VerticalLineTo { y } => {
                    min_x = min_x.min(current.x);
                    max_x = max_x.max(current.x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    current.y = y;
                }
                PathCommand::ClosePath => current = subpath_start,
                PathCommand::QuadraticCurveTo { x1, y1, x, y } => {
                    min_x = min_x.min(x1).min(x);
                    min_y = min_y.min(y1).min(y);
                    max_x = max_x.max(x1).max(x);
                    max_y = max_y.max(y1).max(y);
                    current = Point::new(x, y);
                }
                PathCommand::CubicCurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    min_x = min_x.min(x1).min(x2).min(x);
                    min_y = min_y.min(y1).min(y2).min(y);
                    max_x = max_x.max(x1).max(x2).max(x);
                    max_y = max_y.max(y1).max(y2).max(y);
                    current = Point::new(x, y);
                }
                PathCommand::Arc {
                    x,
                    y,
                    radius,
                    start_angle,
                    end_angle,
                    ..
                } => {
                    min_x = min_x.min(x - radius);
                    min_y = min_y.min(y - radius);
                    max_x = max_x.max(x + radius);
                    max_y = max_y.max(y + radius);
                    let start_x = x + radius * start_angle.cos();
                    let start_y = y + radius * start_angle.sin();
                    min_x = min_x.min(start_x);
                    min_y = min_y.min(start_x.min(start_y));
                    max_x = max_x.max(start_x);
                    max_y = max_y.max(start_y);
                    current =
                        Point::new(x + radius * end_angle.cos(), y + radius * end_angle.sin());
                }
                PathCommand::EllipticalArc {
                    x,
                    y,
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                } => {
                    let end = Point::new(x, y);
                    let mut candidates = vec![current, end];
                    if let Some(arc) = elliptical_arc_center(
                        current,
                        end,
                        rx,
                        ry,
                        x_axis_rotation,
                        large_arc,
                        sweep,
                    ) {
                        let (sin_phi, cos_phi) = arc.phi.sin_cos();
                        let x_extreme = (-arc.ry * sin_phi).atan2(arc.rx * cos_phi);
                        let y_extreme = (arc.ry * cos_phi).atan2(arc.rx * sin_phi);
                        for angle in [x_extreme, x_extreme + PI, y_extreme, y_extreme + PI] {
                            if arc.contains_angle(angle) {
                                candidates.push(arc.point_at(angle));
                            }
                        }
                    }
                    for point in candidates {
                        min_x = min_x.min(point.x);
                        min_y = min_y.min(point.y);
                        max_x = max_x.max(point.x);
                        max_y = max_y.max(point.y);
                    }
                    current = end;
                }
                PathCommand::Rect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x + width);
                    max_y = max_y.max(y + height);
                }
            }
        }

        Some((min_x, min_y, max_x, max_y))
    }

    /// Flatten the path into line segments.
    pub fn flatten(&self, tolerance: f64) -> Vec<Point> {
        let tolerance = sanitize_tolerance(tolerance);
        let mut points = Vec::new();
        let mut current = Point::default();
        let mut start = Point::default();

        for cmd in &self.commands {
            match *cmd {
                PathCommand::MoveTo { x, y } => {
                    current = Point::new(x, y);
                    start = current;
                    points.push(current);
                }
                PathCommand::LineTo { x, y } => {
                    current = Point::new(x, y);
                    points.push(current);
                }
                PathCommand::HorizontalLineTo { x } => {
                    current.x = x;
                    points.push(current);
                }
                PathCommand::VerticalLineTo { y } => {
                    current.y = y;
                    points.push(current);
                }
                PathCommand::ClosePath => {
                    if current.distance(&start) > tolerance {
                        points.push(start);
                    }
                    current = start;
                }
                PathCommand::QuadraticCurveTo { x1, y1, x, y } => {
                    let control = Point::new(x1, y1);
                    let end = Point::new(x, y);
                    flatten_quadratic(&current, &control, &end, tolerance, &mut points);
                    current = end;
                }
                PathCommand::CubicCurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    let c1 = Point::new(x1, y1);
                    let c2 = Point::new(x2, y2);
                    let end = Point::new(x, y);
                    flatten_cubic(&current, &c1, &c2, &end, tolerance, &mut points);
                    current = end;
                }
                PathCommand::Arc {
                    x,
                    y,
                    radius,
                    start_angle,
                    end_angle,
                    anticlockwise,
                } => {
                    flatten_arc(
                        x,
                        y,
                        radius,
                        start_angle,
                        end_angle,
                        anticlockwise,
                        tolerance,
                        &mut points,
                    );
                    current =
                        Point::new(x + radius * end_angle.cos(), y + radius * end_angle.sin());
                }
                PathCommand::EllipticalArc {
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                    x,
                    y,
                } => {
                    let end = Point::new(x, y);
                    flatten_elliptical_arc(
                        current,
                        end,
                        rx,
                        ry,
                        x_axis_rotation,
                        large_arc,
                        sweep,
                        tolerance,
                        &mut points,
                    );
                    current = end;
                }
                PathCommand::Rect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    points.push(Point::new(x, y));
                    points.push(Point::new(x + width, y));
                    points.push(Point::new(x + width, y + height));
                    points.push(Point::new(x, y + height));
                    points.push(Point::new(x, y));
                    current = Point::new(x, y);
                }
            }
        }

        points
    }

    /// Write the SVG path string representation into `buf`.
    pub fn write_svg_string(&self, buf: &mut String) {
        self.write_svg_with_precision(self.precision, buf);
    }

    /// Write the SVG path string representation rounded to `digits` decimal places into `buf`.
    pub fn write_svg_string_rounded(&self, digits: u32, buf: &mut String) {
        self.write_svg_with_precision(Some(digits.min(20)), buf);
    }

    fn write_svg_with_precision(&self, precision: Option<u32>, buf: &mut String) {
        use std::fmt::Write;

        let fmt_num = |v: f64, out: &mut String| {
            let clean = if v == 0.0 { 0.0 } else { v };
            if let Some(d) = precision {
                let factor = 10_f64.powi(d as i32);
                let rounded = (clean * factor).round() / factor;
                let rounded = if rounded == 0.0 { 0.0 } else { rounded };
                write!(out, "{rounded}").unwrap();
            } else {
                write!(out, "{clean}").unwrap();
            }
        };

        let mut has_subpath = false;
        let mut current = Point::default();
        let mut subpath_start = Point::default();

        for cmd in &self.commands {
            if !buf.is_empty() {
                buf.push(' ');
            }

            match *cmd {
                PathCommand::MoveTo { x, y } => {
                    buf.push('M');
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    current = Point::new(x, y);
                    subpath_start = current;
                    has_subpath = true;
                }
                PathCommand::LineTo { x, y } => {
                    buf.push('L');
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    current = Point::new(x, y);
                    has_subpath = true;
                }
                PathCommand::HorizontalLineTo { x } => {
                    buf.push('H');
                    fmt_num(x, buf);
                    current.x = x;
                    has_subpath = true;
                }
                PathCommand::VerticalLineTo { y } => {
                    buf.push('V');
                    fmt_num(y, buf);
                    current.y = y;
                    has_subpath = true;
                }
                PathCommand::ClosePath => {
                    buf.push('Z');
                    current = subpath_start;
                }
                PathCommand::QuadraticCurveTo { x1, y1, x, y } => {
                    buf.push('Q');
                    fmt_num(x1, buf);
                    buf.push(',');
                    fmt_num(y1, buf);
                    buf.push(',');
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    current = Point::new(x, y);
                    has_subpath = true;
                }
                PathCommand::CubicCurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    buf.push('C');
                    fmt_num(x1, buf);
                    buf.push(',');
                    fmt_num(y1, buf);
                    buf.push(',');
                    fmt_num(x2, buf);
                    buf.push(',');
                    fmt_num(y2, buf);
                    buf.push(',');
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    current = Point::new(x, y);
                    has_subpath = true;
                }
                PathCommand::Arc {
                    x,
                    y,
                    radius,
                    start_angle,
                    end_angle,
                    anticlockwise,
                } => {
                    let r = radius.max(0.0);
                    let cw = !anticlockwise;
                    let mut da = if cw {
                        end_angle - start_angle
                    } else {
                        start_angle - end_angle
                    };
                    if da < 0.0 {
                        da = da.rem_euclid(TAU);
                        if da == 0.0 && (end_angle - start_angle).abs() > 1e-6 {
                            da = TAU;
                        }
                    }

                    let x0 = x + r * start_angle.cos();
                    let y0 = y + r * start_angle.sin();
                    let x1 = x + r * end_angle.cos();
                    let y1 = y + r * end_angle.sin();

                    let mut need_space = false;
                    if !has_subpath {
                        buf.push('M');
                        fmt_num(x0, buf);
                        buf.push(',');
                        fmt_num(y0, buf);
                        subpath_start = Point::new(x0, y0);
                        has_subpath = true;
                        need_space = true;
                    } else if (current.x - x0).hypot(current.y - y0) > 1e-6 {
                        buf.push('L');
                        fmt_num(x0, buf);
                        buf.push(',');
                        fmt_num(y0, buf);
                        need_space = true;
                    }

                    if r > 1e-12 {
                        let sweep_flag = i32::from(cw);
                        if da >= TAU - 1e-6 {
                            let xm = x - r * start_angle.cos();
                            let ym = y - r * start_angle.sin();
                            if need_space {
                                buf.push(' ');
                            }
                            buf.push('A');
                            fmt_num(r, buf);
                            buf.push(',');
                            fmt_num(r, buf);
                            write!(buf, ",0,1,{sweep_flag},").unwrap();
                            fmt_num(xm, buf);
                            buf.push(',');
                            fmt_num(ym, buf);
                            buf.push_str(" A");
                            fmt_num(r, buf);
                            buf.push(',');
                            fmt_num(r, buf);
                            write!(buf, ",0,1,{sweep_flag},").unwrap();
                            fmt_num(x0, buf);
                            buf.push(',');
                            fmt_num(y0, buf);
                            current = Point::new(x0, y0);
                        } else if da > 1e-9 {
                            let large_flag = i32::from(da > PI);
                            if need_space {
                                buf.push(' ');
                            }
                            buf.push('A');
                            fmt_num(r, buf);
                            buf.push(',');
                            fmt_num(r, buf);
                            write!(buf, ",0,{large_flag},{sweep_flag},").unwrap();
                            fmt_num(x1, buf);
                            buf.push(',');
                            fmt_num(y1, buf);
                            current = Point::new(x1, y1);
                        } else {
                            current = Point::new(x0, y0);
                        }
                    } else {
                        current = Point::new(x, y);
                    }
                }
                PathCommand::EllipticalArc {
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                    x,
                    y,
                } => {
                    buf.push('A');
                    fmt_num(rx, buf);
                    buf.push(',');
                    fmt_num(ry, buf);
                    buf.push(',');
                    fmt_num(x_axis_rotation, buf);
                    write!(buf, ",{},{},", i32::from(large_arc), i32::from(sweep)).unwrap();
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    current = Point::new(x, y);
                    has_subpath = true;
                }
                PathCommand::Rect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    buf.push('M');
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    buf.push_str(" L");
                    fmt_num(x + width, buf);
                    buf.push(',');
                    fmt_num(y, buf);
                    buf.push_str(" L");
                    fmt_num(x + width, buf);
                    buf.push(',');
                    fmt_num(y + height, buf);
                    buf.push_str(" L");
                    fmt_num(x, buf);
                    buf.push(',');
                    fmt_num(y + height, buf);
                    buf.push_str(" Z");
                    current = Point::new(x, y);
                    subpath_start = current;
                    has_subpath = true;
                }
            }
        }
    }

    /// Convert to SVG path string.
    pub fn to_svg_string(&self) -> String {
        let mut s = String::with_capacity(self.commands.len() * 24);
        self.write_svg_string(&mut s);
        s
    }

    /// Convert to SVG path string with coordinates rounded to `digits` decimal places.
    pub fn to_svg_string_rounded(&self, digits: u32) -> String {
        let mut s = String::with_capacity(self.commands.len() * 24);
        self.write_svg_string_rounded(digits, &mut s);
        s
    }
}

impl FromStr for Path {
    type Err = PathParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_svg_path(s)
    }
}

struct SvgScanner<'a> {
    bytes: &'a [u8],
    src: &'a str,
    pos: usize,
}

impl<'a> SvgScanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            src,
            pos: 0,
        }
    }

    fn skip_ws_and_commas(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn is_eof(&mut self) -> bool {
        self.skip_ws_and_commas();
        self.pos >= self.bytes.len()
    }

    fn peek_is_command(&mut self) -> bool {
        self.skip_ws_and_commas();
        self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphabetic()
    }

    fn next_command(&mut self) -> Result<char, PathParseError> {
        self.skip_ws_and_commas();
        if self.pos >= self.bytes.len() {
            return Err(PathParseError {
                message: "unexpected end of SVG path".to_string(),
                offset: self.pos,
            });
        }
        let b = self.bytes[self.pos];
        if b.is_ascii_alphabetic() {
            self.pos += 1;
            Ok(b as char)
        } else {
            Err(PathParseError {
                message: format!("expected SVG path command, found '{}'", b as char),
                offset: self.pos,
            })
        }
    }

    fn next_number(&mut self) -> Result<f64, PathParseError> {
        self.skip_ws_and_commas();
        let start = self.pos;
        if start >= self.bytes.len() {
            return Err(PathParseError {
                message: "expected number, found end of input".to_string(),
                offset: start,
            });
        }

        if matches!(self.bytes[self.pos], b'+' | b'-') {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
            saw_digit = true;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
                saw_digit = true;
            }
        }
        if !saw_digit {
            return Err(PathParseError {
                message: "expected numeric coordinate".to_string(),
                offset: start,
            });
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            let exp_pos = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
                exp_digits = true;
            }
            if !exp_digits {
                self.pos = exp_pos;
            }
        }

        let token = &self.src[start..self.pos];
        token.parse::<f64>().map_err(|_| PathParseError {
            message: format!("invalid number '{token}'"),
            offset: start,
        })
    }

    fn next_arc_flag(&mut self) -> Result<bool, PathParseError> {
        self.skip_ws_and_commas();
        if self.pos >= self.bytes.len() {
            return Err(PathParseError {
                message: "expected arc flag ('0' or '1'), found end of input".to_string(),
                offset: self.pos,
            });
        }
        match self.bytes[self.pos] {
            b'0' => {
                self.pos += 1;
                Ok(false)
            }
            b'1' => {
                self.pos += 1;
                Ok(true)
            }
            other => Err(PathParseError {
                message: format!("expected arc flag '0' or '1', found '{}'", other as char),
                offset: self.pos,
            }),
        }
    }
}

/// Maximum input length in bytes accepted by [`Path::from_svg_path`].
pub const MAX_SVG_PATH_BYTES: usize = 16 * 1024 * 1024;

/// Maximum number of SVG path commands (including implicit repeated tuples)
/// accepted by [`Path::from_svg_path`].
pub const MAX_SVG_PATH_COMMANDS: usize = 500_000;

fn parse_svg_path(d: &str) -> Result<Path, PathParseError> {
    if d.len() > MAX_SVG_PATH_BYTES {
        return Err(PathParseError {
            message: format!(
                "SVG path length {} exceeds maximum of {MAX_SVG_PATH_BYTES} bytes",
                d.len()
            ),
            offset: MAX_SVG_PATH_BYTES,
        });
    }
    let mut scanner = SvgScanner::new(d);
    let mut builder = PathBuilder::new();
    let mut last_cubic_ctrl: Option<Point> = None;
    let mut last_quad_ctrl: Option<Point> = None;
    let mut command_count: usize = 0;

    let mut check_command_budget = |offset: usize| -> Result<(), PathParseError> {
        command_count += 1;
        if command_count > MAX_SVG_PATH_COMMANDS {
            return Err(PathParseError {
                message: format!(
                    "SVG path exceeds maximum command count of {MAX_SVG_PATH_COMMANDS}"
                ),
                offset,
            });
        }
        Ok(())
    };

    while !scanner.is_eof() {
        let cmd_offset = scanner.pos;
        let cmd = scanner.next_command()?;
        let is_rel = cmd.is_ascii_lowercase();
        let upper = cmd.to_ascii_uppercase();

        match upper {
            'Z' => {
                check_command_budget(cmd_offset)?;
                builder = builder.close_path();
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            'M' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    let mut x = scanner.next_number()?;
                    let mut y = scanner.next_number()?;
                    if is_rel {
                        let cur = builder.current_point();
                        x += cur.x;
                        y += cur.y;
                    }
                    if first {
                        builder = builder.move_to(x, y);
                        first = false;
                    } else {
                        builder = builder.line_to(x, y);
                    }
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            'L' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let mut x = scanner.next_number()?;
                    let mut y = scanner.next_number()?;
                    if is_rel {
                        let cur = builder.current_point();
                        x += cur.x;
                        y += cur.y;
                    }
                    builder = builder.line_to(x, y);
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            'H' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let mut x = scanner.next_number()?;
                    if is_rel {
                        x += builder.current_point().x;
                    }
                    builder = builder.horizontal_line_to(x);
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            'V' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let mut y = scanner.next_number()?;
                    if is_rel {
                        y += builder.current_point().y;
                    }
                    builder = builder.vertical_line_to(y);
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            'C' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let cur = builder.current_point();
                    let (ox, oy) = if is_rel { (cur.x, cur.y) } else { (0.0, 0.0) };
                    let x1 = scanner.next_number()? + ox;
                    let y1 = scanner.next_number()? + oy;
                    let x2 = scanner.next_number()? + ox;
                    let y2 = scanner.next_number()? + oy;
                    let x = scanner.next_number()? + ox;
                    let y = scanner.next_number()? + oy;
                    builder = builder.cubic_curve_to(x1, y1, x2, y2, x, y);
                    last_cubic_ctrl = Some(Point::new(x2, y2));
                    last_quad_ctrl = None;
                }
            }
            'S' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let cur = builder.current_point();
                    let (ox, oy) = if is_rel { (cur.x, cur.y) } else { (0.0, 0.0) };
                    let (x1, y1) = match last_cubic_ctrl {
                        Some(prev) => (2.0 * cur.x - prev.x, 2.0 * cur.y - prev.y),
                        None => (cur.x, cur.y),
                    };
                    let x2 = scanner.next_number()? + ox;
                    let y2 = scanner.next_number()? + oy;
                    let x = scanner.next_number()? + ox;
                    let y = scanner.next_number()? + oy;
                    builder = builder.cubic_curve_to(x1, y1, x2, y2, x, y);
                    last_cubic_ctrl = Some(Point::new(x2, y2));
                    last_quad_ctrl = None;
                }
            }
            'Q' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let cur = builder.current_point();
                    let (ox, oy) = if is_rel { (cur.x, cur.y) } else { (0.0, 0.0) };
                    let x1 = scanner.next_number()? + ox;
                    let y1 = scanner.next_number()? + oy;
                    let x = scanner.next_number()? + ox;
                    let y = scanner.next_number()? + oy;
                    builder = builder.quadratic_curve_to(x1, y1, x, y);
                    last_quad_ctrl = Some(Point::new(x1, y1));
                    last_cubic_ctrl = None;
                }
            }
            'T' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let cur = builder.current_point();
                    let (ox, oy) = if is_rel { (cur.x, cur.y) } else { (0.0, 0.0) };
                    let (x1, y1) = match last_quad_ctrl {
                        Some(prev) => (2.0 * cur.x - prev.x, 2.0 * cur.y - prev.y),
                        None => (cur.x, cur.y),
                    };
                    let x = scanner.next_number()? + ox;
                    let y = scanner.next_number()? + oy;
                    builder = builder.quadratic_curve_to(x1, y1, x, y);
                    last_quad_ctrl = Some(Point::new(x1, y1));
                    last_cubic_ctrl = None;
                }
            }
            'A' => {
                let mut first = true;
                while first || (!scanner.is_eof() && !scanner.peek_is_command()) {
                    check_command_budget(scanner.pos)?;
                    first = false;
                    let cur = builder.current_point();
                    let (ox, oy) = if is_rel { (cur.x, cur.y) } else { (0.0, 0.0) };
                    let rx = scanner.next_number()?;
                    let ry = scanner.next_number()?;
                    let x_axis_rotation = scanner.next_number()?;
                    let large_arc = scanner.next_arc_flag()?;
                    let sweep = scanner.next_arc_flag()?;
                    let x = scanner.next_number()? + ox;
                    let y = scanner.next_number()? + oy;
                    builder =
                        builder.elliptical_arc(rx, ry, x_axis_rotation, large_arc, sweep, x, y);
                    last_cubic_ctrl = None;
                    last_quad_ctrl = None;
                }
            }
            _ => {
                return Err(PathParseError {
                    message: format!("unsupported SVG path command '{cmd}'"),
                    offset: cmd_offset,
                });
            }
        }
    }

    Ok(builder.build())
}
