//! Chord Diagram Layout (d3-chord)
//!
//! Visualizes relationships or flows between a set of nodes using a circular layout.
//! Supports symmetric (`ChordLayout::new()`), directed (`ChordLayout::directed()`),
//! and transposed (`ChordLayout::transpose()`) modes, plus standard and arrow-headed
//! ribbons (`RibbonGenerator::arrow_head_radius(...)`).

use std::f64::consts::PI;
use std::fmt;

use crate::util::scratch::path_to_string;

/// A chord representing a flow between source and target
#[derive(Debug, Clone)]
pub struct Chord {
    pub source: ChordSubgroup,
    pub target: ChordSubgroup,
}

/// A subgroup within a chord (one end of the flow)
#[derive(Debug, Clone)]
pub struct ChordSubgroup {
    pub index: usize,
    pub start_angle: f64,
    pub end_angle: f64,
    pub value: f64,
}

/// A group (arc) representing a node
#[derive(Debug, Clone)]
pub struct ChordGroup {
    pub index: usize,
    pub start_angle: f64,
    pub end_angle: f64,
    pub value: f64,
}

/// Chord layout configuration
#[derive(Debug, Clone)]
pub struct ChordLayout {
    pub pad_angle: f64,
    pub sort_groups: Option<fn(f64, f64) -> std::cmp::Ordering>,
    pub sort_subgroups: Option<fn(f64, f64) -> std::cmp::Ordering>,
    pub sort_chords: Option<fn(f64, f64) -> std::cmp::Ordering>,
    pub directed: bool,
    pub transpose: bool,
}

impl Default for ChordLayout {
    fn default() -> Self {
        Self {
            pad_angle: 0.0,
            sort_groups: None,
            sort_subgroups: None,
            sort_chords: None,
            directed: false,
            transpose: false,
        }
    }
}

#[derive(Debug)]
pub struct ChordResult {
    pub chords: Vec<Chord>,
    pub groups: Vec<ChordGroup>,
}

/// Recoverable errors for chord layout input validation.
#[derive(Debug, Clone, PartialEq)]
pub enum ChordLayoutError {
    /// The matrix must be square: every row must have the same length as the
    /// number of rows.
    NonSquareMatrix {
        row: usize,
        expected: usize,
        actual: usize,
    },
    /// Chord values must be finite.
    NonFiniteValue {
        row: usize,
        column: usize,
        value: f64,
    },
    /// Chord values must be zero or positive.
    NegativeValue {
        row: usize,
        column: usize,
        value: f64,
    },
}

impl fmt::Display for ChordLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonSquareMatrix {
                row,
                expected,
                actual,
            } => write!(
                f,
                "chord matrix row {row} has length {actual}; expected {expected}"
            ),
            Self::NonFiniteValue { row, column, value } => write!(
                f,
                "chord matrix value at row {row}, column {column} is not finite: {value}"
            ),
            Self::NegativeValue { row, column, value } => write!(
                f,
                "chord matrix value at row {row}, column {column} is negative: {value}"
            ),
        }
    }
}

impl std::error::Error for ChordLayoutError {}

impl ChordLayout {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a directed chord layout (`d3.chordDirected()`), emitting one directed chord per
    /// positive `(i, j)` cell and sizing group arcs by outgoing + incoming flow.
    pub fn new_directed() -> Self {
        Self::default().directed()
    }

    /// Create a transposed chord layout (`d3.chordTranspose()`).
    pub fn new_transpose() -> Self {
        Self::default().transpose()
    }

    /// Enable directed chord layout (`d3.chordDirected()`).
    pub fn directed(mut self) -> Self {
        self.directed = true;
        self
    }

    /// Transpose input matrix flows (`matrix[j][i]` instead of `matrix[i][j]`, matching `d3.chordTranspose()`).
    pub fn transpose(mut self) -> Self {
        self.transpose = true;
        self
    }

    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    pub fn sort_groups(mut self, f: fn(f64, f64) -> std::cmp::Ordering) -> Self {
        self.sort_groups = Some(f);
        self
    }

    pub fn sort_subgroups(mut self, f: fn(f64, f64) -> std::cmp::Ordering) -> Self {
        self.sort_subgroups = Some(f);
        self
    }

    pub fn sort_chords(mut self, f: fn(f64, f64) -> std::cmp::Ordering) -> Self {
        self.sort_chords = Some(f);
        self
    }

    #[inline]
    fn cell(&self, matrix: &[Vec<f64>], i: usize, j: usize) -> f64 {
        if self.transpose {
            matrix[j][i]
        } else {
            matrix[i][j]
        }
    }

    pub fn compute(&self, matrix: &[Vec<f64>]) -> ChordResult {
        self.try_compute(matrix)
            .expect("ChordLayout::compute requires a square matrix with finite non-negative values")
    }

    pub fn try_compute(&self, matrix: &[Vec<f64>]) -> Result<ChordResult, ChordLayoutError> {
        let n = matrix.len();
        if n == 0 {
            return Ok(ChordResult {
                chords: vec![],
                groups: vec![],
            });
        }

        validate_matrix(matrix)?;

        if self.directed {
            return Ok(self.compute_directed_validated(matrix));
        }

        // 1. Compute group values
        let mut group_values = vec![0.0; n];
        let mut total_value = 0.0;

        for (i, group_val) in group_values.iter_mut().enumerate() {
            for j in 0..n {
                let v = self.cell(matrix, i, j);
                *group_val += v;
                total_value += v;
            }
        }

        // 2. Compute group angles
        let transform_k = if total_value > 0.0 {
            (2.0 * PI - self.pad_angle * n as f64).max(0.0) / total_value
        } else {
            0.0
        };

        let mut groups = Vec::with_capacity(n);
        let mut current_angle = 0.0;
        let mut group_order: Vec<usize> = (0..n).collect();

        if let Some(cmp_fn) = self.sort_groups {
            group_order.sort_by(|&a, &b| cmp_fn(group_values[a], group_values[b]));
        }

        for &i in &group_order {
            let value = group_values[i];
            let start_angle = current_angle;
            let end_angle = start_angle + value * transform_k;
            groups.push(ChordGroup {
                index: i,
                start_angle,
                end_angle,
                value,
            });
            current_angle = end_angle + self.pad_angle;
        }
        groups.sort_by_key(|group| group.index);

        // 3. Determine subgroup ordering per group
        let subgroup_orders: Vec<Vec<usize>> = (0..n)
            .map(|i| {
                let mut indices: Vec<usize> = (0..n).collect();
                if let Some(cmp_fn) = self.sort_subgroups {
                    indices.sort_by(|&a, &b| cmp_fn(self.cell(matrix, i, a), self.cell(matrix, i, b)));
                }
                indices
            })
            .collect();

        // 4. Pre-compute subgroup angles
        let mut subgroup_angles: Vec<Vec<(f64, f64)>> = vec![vec![(0.0, 0.0); n]; n];
        let mut group_angular_positions = groups.iter().map(|g| g.start_angle).collect::<Vec<_>>();

        for i in 0..n {
            for &j in &subgroup_orders[i] {
                let value = self.cell(matrix, i, j);
                let start = group_angular_positions[i];
                let end = start + value * transform_k;
                subgroup_angles[i][j] = (start, end);
                group_angular_positions[i] = end;
            }
        }

        // 5. Build chords by pairing (i, j) with j >= i
        let mut chords = Vec::new();
        for i in 0..n {
            for j in i..n {
                let v_ij = self.cell(matrix, i, j);
                let v_ji = self.cell(matrix, j, i);

                if v_ij > 0.0 || v_ji > 0.0 {
                    let (start_i, end_i) = subgroup_angles[i][j];
                    let (start_j, end_j) = subgroup_angles[j][i];

                    let source = ChordSubgroup {
                        index: i,
                        start_angle: start_i,
                        end_angle: end_i,
                        value: v_ij,
                    };

                    let target = ChordSubgroup {
                        index: j,
                        start_angle: start_j,
                        end_angle: end_j,
                        value: v_ji,
                    };

                    chords.push(Chord { source, target });
                }
            }
        }

        if let Some(cmp_fn) = self.sort_chords {
            chords.sort_by(|a, b| {
                let sum_a = a.source.value + a.target.value;
                let sum_b = b.source.value + b.target.value;
                cmp_fn(sum_a, sum_b)
            });
        }

        Ok(ChordResult { chords, groups })
    }

    /// Directed chord layout (`d3.chordDirected`): each group arc spans its outgoing links
    /// followed by incoming non-self links, and each positive `(i, j)` cell emits a directed chord.
    fn compute_directed_validated(&self, matrix: &[Vec<f64>]) -> ChordResult {
        let n = matrix.len();
        let mut group_values = vec![0.0; n];
        let mut total_value = 0.0;

        for (i, group_val) in group_values.iter_mut().enumerate() {
            for j in 0..n {
                let out_v = self.cell(matrix, i, j);
                let in_v = if i == j { 0.0 } else { self.cell(matrix, j, i) };
                *group_val += out_v + in_v;
            }
            total_value += *group_val;
        }

        let transform_k = if total_value > 0.0 {
            (2.0 * PI - self.pad_angle * n as f64).max(0.0) / total_value
        } else {
            0.0
        };

        let mut groups = Vec::with_capacity(n);
        let mut current_angle = 0.0;
        let mut group_order: Vec<usize> = (0..n).collect();
        if let Some(cmp_fn) = self.sort_groups {
            group_order.sort_by(|&a, &b| cmp_fn(group_values[a], group_values[b]));
        }

        for &i in &group_order {
            let value = group_values[i];
            let start_angle = current_angle;
            let end_angle = start_angle + value * transform_k;
            groups.push(ChordGroup {
                index: i,
                start_angle,
                end_angle,
                value,
            });
            current_angle = end_angle + self.pad_angle;
        }
        groups.sort_by_key(|g| g.index);

        let mut cursors: Vec<f64> = groups.iter().map(|g| g.start_angle).collect();
        let mut out_angles = vec![vec![(0.0, 0.0); n]; n];
        let mut in_angles = vec![vec![(0.0, 0.0); n]; n];

        for i in 0..n {
            let mut targets: Vec<usize> = (0..n).collect();
            if let Some(cmp_fn) = self.sort_subgroups {
                targets.sort_by(|&a, &b| cmp_fn(self.cell(matrix, i, a), self.cell(matrix, i, b)));
            }
            for &j in &targets {
                let v = self.cell(matrix, i, j);
                let start = cursors[i];
                let end = start + v * transform_k;
                out_angles[i][j] = (start, end);
                cursors[i] = end;
            }

            let mut sources: Vec<usize> = (0..n).filter(|&j| j != i).collect();
            if let Some(cmp_fn) = self.sort_subgroups {
                sources.sort_by(|&a, &b| cmp_fn(self.cell(matrix, a, i), self.cell(matrix, b, i)));
            }
            for &j in &sources {
                let v = self.cell(matrix, j, i);
                let start = cursors[i];
                let end = start + v * transform_k;
                in_angles[j][i] = (start, end);
                cursors[i] = end;
            }
        }

        let mut chords = Vec::new();
        for i in 0..n {
            for j in 0..n {
                let v = self.cell(matrix, i, j);
                if v > 0.0 {
                    let (sa0, sa1) = out_angles[i][j];
                    let (ta0, ta1) = if i == j {
                        (sa0, sa1)
                    } else {
                        in_angles[i][j]
                    };
                    chords.push(Chord {
                        source: ChordSubgroup {
                            index: i,
                            start_angle: sa0,
                            end_angle: sa1,
                            value: v,
                        },
                        target: ChordSubgroup {
                            index: j,
                            start_angle: ta0,
                            end_angle: ta1,
                            value: v,
                        },
                    });
                }
            }
        }

        if let Some(cmp_fn) = self.sort_chords {
            chords.sort_by(|a, b| cmp_fn(a.source.value, b.source.value));
        }

        ChordResult { chords, groups }
    }
}

fn validate_matrix(matrix: &[Vec<f64>]) -> Result<(), ChordLayoutError> {
    let n = matrix.len();
    for (row_index, row) in matrix.iter().enumerate() {
        if row.len() != n {
            return Err(ChordLayoutError::NonSquareMatrix {
                row: row_index,
                expected: n,
                actual: row.len(),
            });
        }

        for (column_index, value) in row.iter().copied().enumerate() {
            if !value.is_finite() {
                return Err(ChordLayoutError::NonFiniteValue {
                    row: row_index,
                    column: column_index,
                    value,
                });
            }
            if value < 0.0 {
                return Err(ChordLayoutError::NegativeValue {
                    row: row_index,
                    column: column_index,
                    value,
                });
            }
        }
    }

    Ok(())
}

/// Generates SVG path data for a ribbon (chord), with optional `arrow_head_radius` (`d3.ribbonArrow()`).
#[derive(Debug, Clone)]
pub struct RibbonGenerator {
    pub radius: f64,
    pub center_x: f64,
    pub center_y: f64,
    pub arrow_head_radius: f64,
}

impl RibbonGenerator {
    pub fn new(radius: f64) -> Self {
        Self {
            radius,
            center_x: 0.0,
            center_y: 0.0,
            arrow_head_radius: 0.0,
        }
    }

    pub fn center(mut self, x: f64, y: f64) -> Self {
        self.center_x = x;
        self.center_y = y;
        self
    }

    /// Add a directional arrowhead of radial length `r` at the target end (`d3.ribbonArrow().headRadius(r)`).
    pub fn arrow_head_radius(mut self, r: f64) -> Self {
        self.arrow_head_radius = if r.is_finite() && r > 0.0 { r } else { 0.0 };
        self
    }

    pub fn generate_path(&self, chord: &Chord) -> crate::shape::path::Path {
        use crate::shape::path::PathBuilder;

        let r = self.radius;
        let cx = self.center_x;
        let cy = self.center_y;

        let sa0 = chord.source.start_angle - PI / 2.0;
        let sa1 = chord.source.end_angle - PI / 2.0;

        let sx0 = cx + r * sa0.cos();
        let sy0 = cy + r * sa0.sin();

        // Self-chord (`source.index == target.index` and identical arc): single-arc loop through center.
        if chord.source.index == chord.target.index
            && (chord.source.start_angle - chord.target.start_angle).abs() <= 1e-9
            && (chord.source.end_angle - chord.target.end_angle).abs() <= 1e-9
        {
            return PathBuilder::new()
                .move_to(sx0, sy0)
                .arc(cx, cy, r, sa0, sa1, false)
                .quadratic_curve_to(cx, cy, sx0, sy0)
                .close_path()
                .build();
        }

        let ta0 = chord.target.start_angle - PI / 2.0;
        let ta1 = chord.target.end_angle - PI / 2.0;

        if self.arrow_head_radius > 0.0 {
            let tr = (r - self.arrow_head_radius).max(0.0);
            let tm = f64::midpoint(ta0, ta1);
            return PathBuilder::new()
                .move_to(sx0, sy0)
                .arc(cx, cy, r, sa0, sa1, false)
                .quadratic_curve_to(cx, cy, cx + tr * ta0.cos(), cy + tr * ta0.sin())
                .line_to(cx + r * tm.cos(), cy + r * tm.sin())
                .line_to(cx + tr * ta1.cos(), cy + tr * ta1.sin())
                .quadratic_curve_to(cx, cy, sx0, sy0)
                .close_path()
                .build();
        }

        let tx0 = cx + r * ta0.cos();
        let ty0 = cy + r * ta0.sin();

        PathBuilder::new()
            .move_to(sx0, sy0)
            .arc(cx, cy, r, sa0, sa1, false)
            .quadratic_curve_to(cx, cy, tx0, ty0)
            .arc(cx, cy, r, ta0, ta1, false)
            .quadratic_curve_to(cx, cy, sx0, sy0)
            .close_path()
            .build()
    }

    pub fn generate(&self, chord: &Chord) -> String {
        path_to_string(&self.generate_path(chord))
    }
}

#[cfg(test)]
mod tests {
    use super::{ChordLayout, ChordLayoutError, RibbonGenerator};
    use std::cmp::Ordering;

    fn descending(a: f64, b: f64) -> Ordering {
        b.partial_cmp(&a).unwrap_or(Ordering::Equal)
    }

    #[test]
    fn sort_groups_orders_group_angles_without_reindexing_results() {
        let matrix = vec![
            vec![1.0, 1.0, 1.0],
            vec![4.0, 4.0, 4.0],
            vec![2.0, 2.0, 2.0],
        ];

        let result = ChordLayout::new()
            .sort_groups(descending)
            .try_compute(&matrix)
            .unwrap();

        assert_eq!(
            result.groups.iter().map(|g| g.index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(result.groups[1].start_angle, 0.0);
        assert!(result.groups[2].start_angle > result.groups[1].start_angle);
        assert!(result.groups[0].start_angle > result.groups[2].start_angle);
    }

    #[test]
    fn sort_subgroups_uses_sorted_values_within_each_group() {
        let matrix = vec![
            vec![1.0, 3.0, 2.0],
            vec![0.0, 0.0, 0.0],
            vec![0.0, 0.0, 0.0],
        ];

        let result = ChordLayout::new()
            .sort_subgroups(descending)
            .try_compute(&matrix)
            .unwrap();
        let source_to_one = result
            .chords
            .iter()
            .find(|chord| chord.source.index == 0 && chord.target.index == 1)
            .unwrap();
        let source_to_two = result
            .chords
            .iter()
            .find(|chord| chord.source.index == 0 && chord.target.index == 2)
            .unwrap();
        let source_to_zero = result
            .chords
            .iter()
            .find(|chord| chord.source.index == 0 && chord.target.index == 0)
            .unwrap();

        assert!(source_to_one.source.start_angle < source_to_two.source.start_angle);
        assert!(source_to_two.source.start_angle < source_to_zero.source.start_angle);
    }

    #[test]
    fn directed_and_ribbon_arrow_and_self_chord_work() {
        let matrix = vec![vec![2.0, 5.0], vec![1.0, 0.0]];
        let directed = ChordLayout::new().directed().compute(&matrix);
        assert_eq!(directed.chords.len(), 3); // (0,0), (0,1), (1,0)

        let ribbon = RibbonGenerator::new(100.0).arrow_head_radius(10.0);
        for c in &directed.chords {
            let svg = ribbon.generate(c);
            assert!(svg.starts_with('M'));
            assert!(svg.ends_with('Z'));
        }
    }

    #[test]
    fn try_compute_rejects_ragged_matrices() {
        let err = ChordLayout::new()
            .try_compute(&[vec![1.0, 2.0], vec![3.0]])
            .unwrap_err();

        assert_eq!(
            err,
            ChordLayoutError::NonSquareMatrix {
                row: 1,
                expected: 2,
                actual: 1
            }
        );
    }

    #[test]
    fn try_compute_rejects_nan_and_negative_values() {
        match ChordLayout::new()
            .try_compute(&[vec![0.0, f64::NAN], vec![0.0, 0.0]])
            .unwrap_err()
        {
            ChordLayoutError::NonFiniteValue { row, column, value } => {
                assert_eq!(row, 0);
                assert_eq!(column, 1);
                assert!(value.is_nan());
            }
            other => panic!("unexpected error: {other:?}"),
        }

        assert_eq!(
            ChordLayout::new()
                .try_compute(&[vec![0.0, 0.0], vec![-1.0, 0.0]])
                .unwrap_err(),
            ChordLayoutError::NegativeValue {
                row: 1,
                column: 0,
                value: -1.0
            }
        );
    }
}
