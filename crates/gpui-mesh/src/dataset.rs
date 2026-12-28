//! Dataset storage: positions, VTK-style cells, and fields.

// Rust guideline compliant 2026-02-21

use crate::field::{Association, Field, FieldData};
use crate::structured_boundary::CachedHexGrid;
use std::fmt;
use std::sync::{Arc, OnceLock};

/// Cell kinds supported by the dataset model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CellType {
    /// Single point.
    Vertex,
    /// 2-node segment.
    Line,
    /// 3-node triangle.
    Triangle,
    /// 4-node quadrilateral.
    Quad,
    /// 4-node tetrahedron.
    Tetra,
    /// 8-node hexahedron.
    Hexahedron,
    /// 6-node wedge (triangular prism).
    Wedge,
    /// 5-node pyramid.
    Pyramid,
    /// Variable-node polygon (3 or more nodes, planar surface cell).
    Polygon,
    /// 6-node quadratic triangle (`[v0, v1, v2, e01, e12, e20]`).
    Tri6,
    /// 8-node serendipity quadratic quad (`[v0..v3, e01, e12, e23, e30]`).
    Quad8,
    /// 9-node biquadratic Lagrangian quad (`[v0..v3, e01, e12, e23, e30, center]`).
    Quad9,
    /// 10-node quadratic tetrahedron (`[v0..v3, e01, e12, e20, e03, e13, e23]`).
    Tet10,
    /// 18-node biquadratic triangular prism (`[v0..v5, 6 tri edges, 3 vert edges, 3 quad face centers]`).
    Pri18,
}

impl CellType {
    /// Topological dimension: vertex 0, line 1, surface 2, volume 3.
    #[inline]
    #[must_use]
    pub const fn dimension(self) -> u8 {
        match self {
            Self::Vertex => 0,
            Self::Line => 1,
            Self::Triangle | Self::Quad | Self::Polygon | Self::Tri6 | Self::Quad8 | Self::Quad9 => 2,
            Self::Tetra | Self::Hexahedron | Self::Wedge | Self::Pyramid | Self::Tet10 | Self::Pri18 => 3,
        }
    }

    /// Fixed node count for this cell kind.
    #[must_use]
    pub fn node_count(self) -> usize {
        match self {
            Self::Vertex => 1,
            Self::Line => 2,
            Self::Triangle => 3,
            Self::Quad => 4,
            Self::Tetra => 4,
            Self::Hexahedron => 8,
            Self::Wedge => 6,
            Self::Pyramid => 5,
            Self::Tri6 => 6,
            Self::Quad8 => 8,
            Self::Quad9 => 9,
            Self::Tet10 => 10,
            Self::Pri18 => 18,
            // Variable: validated as >= 3 nodes instead of a fixed count.
            Self::Polygon => 0,
        }
    }

    /// Whether this is a volume (3D) cell.
    #[must_use]
    pub fn is_volume(self) -> bool {
        matches!(
            self,
            Self::Tetra
                | Self::Hexahedron
                | Self::Wedge
                | Self::Pyramid
                | Self::Tet10
                | Self::Pri18
        )
    }

    /// Whether this is a surface (2D) cell.
    #[must_use]
    pub fn is_surface(self) -> bool {
        matches!(
            self,
            Self::Triangle
                | Self::Quad
                | Self::Polygon
                | Self::Tri6
                | Self::Quad8
                | Self::Quad9
        )
    }

    /// Whether this is a higher-order curvilinear cell.
    #[must_use]
    pub const fn is_quadratic(self) -> bool {
        matches!(
            self,
            Self::Tri6 | Self::Quad8 | Self::Quad9 | Self::Tet10 | Self::Pri18
        )
    }

    /// Corner vertex count (excluding midside/face/bubble nodes).
    #[must_use]
    pub fn corner_count(self) -> usize {
        match self {
            Self::Tri6 => 3,
            Self::Quad8 | Self::Quad9 => 4,
            Self::Tet10 => 4,
            Self::Pri18 => 6,
            other => other.node_count(),
        }
    }
}

/// VTK-style cell storage: per-cell types, offsets, and connectivity.
///
/// `offsets` has one more entry than the cell count; cell `i` occupies
/// `connectivity[offsets[i]..offsets[i+1]]`. Offsets are `u64` and
/// connectivity is `u32`, so a single dataset can address far more cells
/// and connectivity entries than fit in a single GPU buffer; GPU consumers
/// split the surface through [`crate::surface_chunks`].
#[derive(Debug, Clone, PartialEq)]
pub struct Cells {
    /// One type per cell.
    pub types: Arc<[CellType]>,
    /// Start offset of each cell in `connectivity`, plus a trailing end.
    pub offsets: Arc<[u64]>,
    /// Node indices into the dataset positions.
    pub connectivity: Arc<[u32]>,
}

impl Cells {
    /// Builds cells from per-cell node lists.
    pub fn from_cells(cells: &[(CellType, &[u32])]) -> Self {
        let mut types = Vec::with_capacity(cells.len());
        let mut offsets = Vec::with_capacity(cells.len() + 1);
        let mut connectivity = Vec::new();
        offsets.push(0u64);
        for (ty, nodes) in cells {
            types.push(*ty);
            connectivity.extend_from_slice(nodes);
            offsets.push(connectivity.len() as u64);
        }
        Self {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        }
    }

    /// Convenience constructor for indexed line segments.
    pub fn lines(lines: &[[u32; 2]]) -> Self {
        let mut offsets = Vec::with_capacity(lines.len() + 1);
        let mut connectivity = Vec::with_capacity(lines.len() * 2);
        offsets.push(0);
        for line in lines {
            connectivity.extend_from_slice(line);
            offsets.push(connectivity.len() as u64);
        }
        Self {
            types: vec![CellType::Line; lines.len()].into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        }
    }

    /// Convenience constructor for an all-triangle surface.
    pub fn triangles(triangles: &[[u32; 3]]) -> Self {
        let mut offsets = Vec::with_capacity(triangles.len() + 1);
        let mut connectivity = Vec::with_capacity(triangles.len() * 3);
        offsets.push(0u64);
        for tri in triangles {
            connectivity.extend_from_slice(tri);
            offsets.push(connectivity.len() as u64);
        }
        Self {
            types: vec![CellType::Triangle; triangles.len()].into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        }
    }

    /// Number of cells.
    #[must_use]
    pub fn len(&self) -> usize {
        self.types.len()
    }

    /// Whether there are no cells.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// Node indices of cell `index`, when in range.
    #[must_use]
    pub fn cell(&self, index: usize) -> Option<&[u32]> {
        let start = *self.offsets.get(index)? as usize;
        let end = *self.offsets.get(index + 1)? as usize;
        self.connectivity.get(start..end)
    }
}

/// Axis-aligned bounds in dataset coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Minimum corner.
    pub min: [f64; 3],
    /// Maximum corner.
    pub max: [f64; 3],
}

impl Bounds {
    /// Centre of the bounds.
    #[must_use]
    pub fn center(&self) -> [f64; 3] {
        [
            f64::midpoint(self.min[0], self.max[0]),
            f64::midpoint(self.min[1], self.max[1]),
            f64::midpoint(self.min[2], self.max[2]),
        ]
    }

    /// Largest extent over the three axes; zero for a single point.
    #[must_use]
    pub fn diagonal(&self) -> f64 {
        let dx = self.max[0] - self.min[0];
        let dy = self.max[1] - self.min[1];
        let dz = self.max[2] - self.min[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// Broad dataset category, derived from its cell types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataSetKind {
    /// Only vertex/line/triangle/quad cells.
    Surface,
    /// At least one volume cell.
    Volume,
    /// No cells.
    Empty,
}

/// Validation failures for datasets and fields.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MeshError {
    /// A requested construction exceeds an address or array-workspace limit.
    #[error("{resource} requires {requested}, limit is {limit}")]
    ResourceLimit {
        /// Limited count or byte category.
        resource: &'static str,
        /// Requested count/bytes; `u64::MAX` represents arithmetic overflow.
        requested: u64,
        /// Effective limit.
        limit: u64,
    },
    /// Reserving a checked construction buffer failed.
    #[error("could not allocate {bytes} bytes for mesh construction")]
    Allocation {
        /// Requested buffer element bytes.
        bytes: u64,
    },
    /// Curvilinear positions must match the checked dimension product.
    #[error("grid has {positions} positions, expected {expected}")]
    GridPositionCountMismatch {
        /// Provided position count.
        positions: usize,
        /// Checked dimension product.
        expected: usize,
    },
    /// Time-series steps are inconsistent with each other.
    #[error("invalid time series: {reason}")]
    InvalidTimeSeries {
        /// What is inconsistent.
        reason: String,
    },
    /// Nonempty cells require positions.
    #[error("positions array is empty")]
    EmptyPositions,
    /// Every position component must be finite.
    #[error("position {index} is not finite")]
    NonFinitePosition {
        /// Index of the offending position.
        index: usize,
    },
    /// Offsets must hold exactly one more entry than the cell count.
    #[error("offsets length {offsets} != cells length {cells} + 1")]
    OffsetsLengthMismatch {
        /// Provided offsets length.
        offsets: usize,
        /// Cell count.
        cells: usize,
    },
    /// Offsets must start at zero, increase monotonically, and end at the connectivity length.
    #[error("offsets are not a valid partition of the connectivity array")]
    InvalidOffsets,
    /// A cell's node count must match its declared type.
    #[error("cell {cell} has {nodes} nodes, expected {expected} for {kind:?}")]
    CellNodeCountMismatch {
        /// Cell index.
        cell: usize,
        /// Actual node count.
        nodes: usize,
        /// Expected node count.
        expected: usize,
        /// Declared cell kind.
        kind: CellType,
    },
    /// Connectivity indices must address existing positions.
    #[error("connectivity index {index} out of range for {positions} positions")]
    IndexOutOfRange {
        /// Offending index value.
        index: u32,
        /// Number of positions.
        positions: usize,
    },
    /// Field length must match its association target.
    #[error("field '{field}' has {values} values, expected {expected} for {association:?}")]
    FieldLengthMismatch {
        /// Field name.
        field: String,
        /// Provided value count.
        values: usize,
        /// Expected value count.
        expected: usize,
        /// Field association.
        association: Association,
    },
    /// Required field was not found on the dataset.
    #[error("missing {association:?} field '{field}'")]
    MissingField {
        /// Missing field name.
        field: String,
        /// Expected field association.
        association: Association,
    },
    /// Field exists but has an incompatible data kind.
    #[error("field '{field}' has {actual} data, expected {expected}")]
    InvalidFieldType {
        /// Field name.
        field: String,
        /// Actual field data kind.
        actual: &'static str,
        /// Expected field data kind.
        expected: &'static str,
    },
    /// A field's declared association must match the array that stores it.
    #[error("field '{field}' declares {declared:?} association but is stored in {stored:?} data")]
    FieldAssociationMismatch {
        /// Field name.
        field: String,
        /// Association declared by the field.
        declared: Association,
        /// Association implied by its storage array.
        stored: Association,
    },
    /// Field names must be unique within each association.
    #[error("duplicate {association:?} field '{field}'")]
    DuplicateField {
        /// Ambiguous field name.
        field: String,
        /// Association containing the duplicate.
        association: Association,
    },
    /// A validity mask must match the field length.
    #[error("field '{field}' validity mask length {mask} != values length {values}")]
    MaskLengthMismatch {
        /// Field name.
        field: String,
        /// Mask length.
        mask: usize,
        /// Value count.
        values: usize,
    },
    /// Unmasked values must be finite; masked entries may be NaN only.
    #[error("field '{field}' value {index} is not finite and not masked")]
    NonFiniteValue {
        /// Field name.
        field: String,
        /// Value index.
        index: usize,
    },
    /// Structured-grid dimensions must each be at least one.
    #[error("structured grid dimensions must be >= 1, got {dims:?}")]
    InvalidDims {
        /// Provided dimensions.
        dims: [usize; 3],
    },
}

/// One dataset: positions, cells, and named point/cell fields.
pub struct DataSet {
    /// Stable dataset identifier.
    pub id: Arc<str>,
    /// Point coordinates, `f64` at the boundary.
    pub positions: Arc<[[f64; 3]]>,
    /// Cell storage.
    pub cells: Cells,
    /// Fields stored per point.
    pub point_data: Vec<Field>,
    /// Fields stored per cell.
    pub cell_data: Vec<Field>,
    /// Memoized canonical hexahedral-grid detection result, validated against
    /// `cells` pointer identity and `point_count`.
    canonical_hex_grid: OnceLock<CachedHexGrid>,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<DataSet>();
};

impl fmt::Debug for DataSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataSet")
            .field("id", &self.id)
            .field("positions", &self.positions)
            .field("cells", &self.cells)
            .field("point_data", &self.point_data)
            .field("cell_data", &self.cell_data)
            .finish_non_exhaustive()
    }
}

impl Clone for DataSet {
    fn clone(&self) -> Self {
        let canonical_hex_grid = match self.canonical_hex_grid.get() {
            Some(cached) if cached.matches(self) => {
                let cell = OnceLock::new();
                let _ = cell.set(cached.clone());
                cell
            }
            _ => OnceLock::new(),
        };
        Self {
            id: self.id.clone(),
            positions: self.positions.clone(),
            cells: self.cells.clone(),
            point_data: self.point_data.clone(),
            cell_data: self.cell_data.clone(),
            canonical_hex_grid,
        }
    }
}

impl PartialEq for DataSet {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.positions == other.positions
            && self.cells == other.cells
            && self.point_data == other.point_data
            && self.cell_data == other.cell_data
    }
}

/// Immutable dataset view whose schema, geometry and fields were validated.
///
/// Retain this borrow to share one validation across multiple read-only
/// operations. The view never copies backing arrays. Mutation of the source is
/// prevented while a view remains in use.
///
/// ```compile_fail
/// use gpui_mesh::{Cells, DataSet};
/// let mut data = DataSet::new("points", vec![[0.0; 3]], Cells::from_cells(&[]));
/// let checked = data.validated().unwrap();
/// data.positions = vec![[f64::NAN; 3]].into();
/// assert_eq!(checked.as_dataset().point_count(), 1);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct ValidatedDataSet<'a> {
    dataset: &'a DataSet,
    uniform_dimension: Option<u8>,
}

impl<'a> ValidatedDataSet<'a> {
    /// Returns the immutable, validated source dataset.
    #[must_use]
    pub fn as_dataset(self) -> &'a DataSet {
        self.dataset
    }

    /// Uniform cell dimension, or `None` for empty/mixed-dimensional cells.
    #[must_use]
    pub fn uniform_cell_dimension(self) -> Option<u8> {
        self.uniform_dimension
    }
}

impl DataSet {
    /// Validates once and returns a reusable immutable view.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::validate`].
    ///
    /// # Examples
    ///
    /// ```
    /// use gpui_mesh::{Cells, DataSet};
    /// let data = DataSet::new("points", vec![[0.0; 3]], Cells::from_cells(&[]));
    /// let checked = data.validated().unwrap();
    /// assert_eq!(checked.as_dataset().point_count(), 1);
    /// ```
    pub fn validated(&self) -> Result<ValidatedDataSet<'_>, MeshError> {
        let uniform_dimension = self.validate_inner::<true>()?;
        Ok(ValidatedDataSet {
            dataset: self,
            uniform_dimension,
        })
    }

    /// Creates a dataset from raw parts. Call [`DataSet::validate`] before use.
    pub fn new(
        id: impl Into<Arc<str>>,
        positions: impl Into<Arc<[[f64; 3]]>>,
        cells: Cells,
    ) -> Self {
        Self {
            id: id.into(),
            positions: positions.into(),
            cells,
            point_data: Vec::new(),
            cell_data: Vec::new(),
            canonical_hex_grid: OnceLock::new(),
        }
    }

    pub(crate) fn canonical_hex_grid_cache(&self) -> &OnceLock<CachedHexGrid> {
        &self.canonical_hex_grid
    }

    pub(crate) fn inherit_cached_hex_grid_from(&self, source: &Self) {
        if let Some(cached) = source.canonical_hex_grid.get()
            && cached.matches(self)
        {
            let _ = self.canonical_hex_grid.set(cached.clone());
        }
    }

    /// Creates a triangle-surface dataset.
    pub fn surface(
        id: impl Into<Arc<str>>,
        positions: impl Into<Arc<[[f64; 3]]>>,
        triangles: &[[u32; 3]],
    ) -> Self {
        Self::new(id, positions, Cells::triangles(triangles))
    }

    /// Adds a field, routing it by association. Returns `self` for chaining.
    #[must_use]
    pub fn with_field(mut self, field: Field) -> Self {
        match field.association {
            Association::Point => self.point_data.push(field),
            Association::Cell => self.cell_data.push(field),
        }
        self
    }

    /// Looks up a point or cell field by name.
    #[must_use]
    pub fn field(&self, association: Association, name: &str) -> Option<&Field> {
        let fields = match association {
            Association::Point => &self.point_data,
            Association::Cell => &self.cell_data,
        };
        fields.iter().find(|f| f.name.as_ref() == name)
    }

    /// Number of points.
    #[must_use]
    pub fn point_count(&self) -> usize {
        self.positions.len()
    }

    /// Number of cells.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Surface or volume classification from cell types.
    #[must_use]
    pub fn kind(&self) -> DataSetKind {
        if self.cells.is_empty() {
            return DataSetKind::Empty;
        }
        if self.cells.types.iter().any(|t| t.is_volume()) {
            DataSetKind::Volume
        } else {
            DataSetKind::Surface
        }
    }

    /// Axis-aligned bounds, or `None` when there are no positions.
    #[must_use]
    pub fn bounds(&self) -> Option<Bounds> {
        let first = *self.positions.first()?;
        let mut bounds = Bounds {
            min: first,
            max: first,
        };
        for p in &self.positions[1..] {
            for (axis, &value) in p.iter().enumerate() {
                bounds.min[axis] = bounds.min[axis].min(value);
                bounds.max[axis] = bounds.max[axis].max(value);
            }
        }
        Some(bounds)
    }

    /// Checked total byte size of positions, cells, and fields.
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        let mut total = (self.positions.len() as u64) * 24;
        total += (self.cells.types.len() as u64) * 8;
        total += (self.cells.offsets.len() as u64) * 8;
        total += (self.cells.connectivity.len() as u64) * 4;
        for field in self.point_data.iter().chain(&self.cell_data) {
            total += field.data.byte_len();
        }
        total
    }

    /// Validates positions, cells, and every field.
    ///
    /// Empty filter results are valid when they contain no cells and all
    /// point/cell fields are empty. Their bounds are `None`.
    ///
    /// # Errors
    ///
    /// Returns the first [`MeshError`] encountered.
    pub fn validate(&self) -> Result<(), MeshError> {
        self.validate_inner::<false>().map(|_| ())
    }

    fn validate_inner<const SUMMARY: bool>(&self) -> Result<Option<u8>, MeshError> {
        if self.positions.is_empty() && !self.cells.is_empty() {
            return Err(MeshError::EmptyPositions);
        }
        for (index, p) in self.positions.iter().enumerate() {
            if !p.iter().all(|c| c.is_finite()) {
                return Err(MeshError::NonFinitePosition { index });
            }
        }
        if self.cells.offsets.len() != self.cells.types.len() + 1 {
            return Err(MeshError::OffsetsLengthMismatch {
                offsets: self.cells.offsets.len(),
                cells: self.cells.types.len(),
            });
        }
        if self.cells.offsets.first() != Some(&0)
            || self.cells.offsets.last() != Some(&(self.cells.connectivity.len() as u64))
            || self.cells.offsets.windows(2).any(|w| w[1] < w[0])
        {
            return Err(MeshError::InvalidOffsets);
        }
        let mut uniform_dimension = if SUMMARY {
            self.cells.types.first().map(|kind| kind.dimension())
        } else {
            None
        };
        for (cell, ty) in self.cells.types.iter().enumerate() {
            if SUMMARY && uniform_dimension.is_some_and(|dimension| dimension != ty.dimension()) {
                uniform_dimension = None;
            }
            let nodes = self.cells.cell(cell).unwrap_or(&[]);
            let bad_len = if *ty == CellType::Polygon {
                nodes.len() < 3
            } else {
                nodes.len() != ty.node_count()
            };
            if bad_len {
                return Err(MeshError::CellNodeCountMismatch {
                    cell,
                    nodes: nodes.len(),
                    expected: ty.node_count(),
                    kind: *ty,
                });
            }
            for &index in nodes {
                if index as usize >= self.positions.len() {
                    return Err(MeshError::IndexOutOfRange {
                        index,
                        positions: self.positions.len(),
                    });
                }
            }
        }
        for (association, fields) in [
            (Association::Point, &self.point_data),
            (Association::Cell, &self.cell_data),
        ] {
            // Ordinary schemas avoid allocation; large schemas avoid quadratic
            // name comparisons. Borrowed names need no string copies or entropy.
            let mut names = (fields.len() > 16).then(std::collections::BTreeSet::new);
            for (index, field) in fields.iter().enumerate() {
                if field.association != association {
                    return Err(MeshError::FieldAssociationMismatch {
                        field: field.name.to_string(),
                        declared: field.association,
                        stored: association,
                    });
                }
                let duplicate = if let Some(names) = &mut names {
                    !names.insert(field.name.as_ref())
                } else {
                    fields[..index]
                        .iter()
                        .any(|previous| previous.name == field.name)
                };
                if duplicate {
                    return Err(MeshError::DuplicateField {
                        field: field.name.to_string(),
                        association,
                    });
                }
                self.validate_field(field)?;
            }
        }
        Ok(uniform_dimension)
    }

    fn validate_field(&self, field: &Field) -> Result<(), MeshError> {
        let expected = match field.association {
            Association::Point => self.positions.len(),
            Association::Cell => self.cells.len(),
        };
        if field.data.len() != expected {
            return Err(MeshError::FieldLengthMismatch {
                field: field.name.to_string(),
                values: field.data.len(),
                expected,
                association: field.association,
            });
        }
        if let Some(mask) = &field.valid
            && mask.len() != field.data.len()
        {
            return Err(MeshError::MaskLengthMismatch {
                field: field.name.to_string(),
                mask: mask.len(),
                values: field.data.len(),
            });
        }
        let masked = |i: usize| field.valid.as_ref().is_some_and(|m| !m[i]);
        let check = |index: usize, value: f64, field: &Field| -> Result<(), MeshError> {
            if value.is_infinite() || (value.is_nan() && !masked(index)) {
                return Err(MeshError::NonFiniteValue {
                    field: field.name.to_string(),
                    index,
                });
            }
            Ok(())
        };
        match &field.data {
            FieldData::Scalar(values) => {
                for (i, v) in values.iter().enumerate() {
                    check(i, *v, field)?;
                }
            }
            FieldData::Vector(values) => {
                for (i, v) in values.iter().enumerate() {
                    for c in v {
                        check(i, *c, field)?;
                    }
                }
            }
            FieldData::Tensor(values) => {
                for (i, v) in values.iter().enumerate() {
                    for c in v {
                        check(i, *c, field)?;
                    }
                }
            }
            FieldData::Complex(values) => {
                for (i, v) in values.iter().enumerate() {
                    for c in v {
                        check(i, *c, field)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_dataset_validates_and_bounds() {
        let ds = DataSet::surface(
            "tri",
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(Field::scalar("pressure", vec![0.0, 1.0, 0.5]).labelled("Pressure", "Pa"));
        assert_eq!(ds.validate(), Ok(()));
        assert_eq!(ds.kind(), DataSetKind::Surface);
        assert_eq!(ds.bounds().unwrap().max, [1.0, 1.0, 0.0]);
        assert_eq!(
            ds.field(Association::Point, "pressure")
                .unwrap()
                .unit
                .as_deref(),
            Some("Pa")
        );
    }

    #[test]
    fn structured_grid_emits_hexahedra() {
        let ds = DataSet::structured_grid("grid", [2, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        assert_eq!(ds.point_count(), 8);
        assert_eq!(ds.cell_count(), 1);
        assert_eq!(ds.kind(), DataSetKind::Volume);
        assert_eq!(ds.validate(), Ok(()));
    }

    #[test]
    fn rejects_bad_index_and_field_length() {
        let bad = DataSet::surface(
            "bad",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 9]],
        );
        assert!(matches!(
            bad.validate(),
            Err(MeshError::IndexOutOfRange { .. })
        ));
        let bad_field = DataSet::surface(
            "bad2",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(Field::scalar("p", vec![1.0]));
        assert!(matches!(
            bad_field.validate(),
            Err(MeshError::FieldLengthMismatch { .. })
        ));
    }
}
