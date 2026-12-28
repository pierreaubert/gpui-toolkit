//! Boundary-surface extraction and bounded-size chunking for large datasets.

// Rust guideline compliant 2026-02-21

use crate::dataset::{CellType, DataSet, MeshError, ValidatedDataSet};
use crate::structured_boundary::CanonicalHexGrid;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::num::NonZeroU8;
#[cfg(test)]
use std::num::NonZeroUsize;

#[derive(Clone, Copy)]
struct Face {
    nodes: [u32; 4],
    // The nonzero length also keeps Option<Face> the same size as Face.
    len: NonZeroU8,
}

impl Face {
    fn new(nodes: &[u32], indices: &[usize; 4]) -> Option<Self> {
        let mut polygon = [0; 4];
        let mut len = 0;
        for &index in indices {
            let point = nodes[index];
            if len == 0 || polygon[len - 1] != point {
                polygon[len] = point;
                len += 1;
            }
        }
        (len >= 3).then(|| Self {
            nodes: polygon,
            len: NonZeroU8::new(len as u8).expect("nonempty face"),
        })
    }

    #[inline]
    fn sorted_nodes(self) -> ([u32; 4], bool) {
        let mut a = self.nodes[0];
        let mut b = self.nodes[1];
        let mut c = self.nodes[2];
        if self.len.get() == 4 {
            let mut d = self.nodes[3];
            // Optimal 5-comparator sorting network for 4 elements.
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if c > d {
                std::mem::swap(&mut c, &mut d);
            }
            if a > c {
                std::mem::swap(&mut a, &mut c);
            }
            if b > d {
                std::mem::swap(&mut b, &mut d);
            }
            if b > c {
                std::mem::swap(&mut b, &mut c);
            }
            ([a, b, c, d], true)
        } else {
            // Optimal 3-comparator sorting network for 3 elements.
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if b > c {
                std::mem::swap(&mut b, &mut c);
            }
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            ([a, b, c, 0], false)
        }
    }

    #[cfg(test)]
    fn key(self) -> [u32; 5] {
        let len = usize::from(self.len.get());
        let mut key = [0; 5];
        key[0] = len as u32;
        key[1..=len].copy_from_slice(&self.nodes[..len]);
        key[1..=len].sort_unstable();
        key
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct FaceOwner {
    // One-based so Option<FaceOwner> needs no extra discriminant.
    cell: NonZeroUsize,
    face: u8,
}

/// Limits temporary volume-face storage during surface extraction.
///
/// Counts face-record element bytes, excluding allocator overhead, source data,
/// chunk remapping/storage, callback-retained output and sorting stack space.
/// Canonical hexahedral grids need no face-record array. This is not a total
/// extraction or process-memory budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceExtractionLimits {
    /// Maximum temporary volume-face record element bytes.
    pub max_face_bytes: u64,
}

impl Default for SurfaceExtractionLimits {
    fn default() -> Self {
        Self {
            // Allow common moderate unstructured meshes without a giant
            // accidental workspace; constrained hosts should choose less.
            max_face_bytes: 64 * 1024 * 1024,
        }
    }
}

struct FaceRecord {
    nodes: [u32; 4],
    /// Bit-packed `(cell << 4) | (u64::from(is_quad) << 3) | u64::from(face)`.
    /// `cell < 2^60` holds whenever `cells.cell(cell)` is `Some`, because
    /// `cells.offsets: Arc<[u64]>` has at most `isize::MAX / 8 < 2^60` entries.
    meta: u64,
}

const _: () = assert!(size_of::<FaceRecord>() == 24);

impl FaceRecord {
    #[inline]
    fn new(nodes: [u32; 4], is_quad: bool, cell: usize, face: u8) -> Self {
        debug_assert!(u64::try_from(cell).is_ok_and(|c| c < (1u64 << 60)));
        debug_assert!(face < 8);
        let meta = ((cell as u64) << 4) | (u64::from(is_quad) << 3) | u64::from(face);
        Self { nodes, meta }
    }

    #[inline]
    fn is_quad(&self) -> bool {
        (self.meta & 0b1000) != 0
    }

    #[inline]
    fn cell(&self) -> usize {
        (self.meta >> 4) as usize
    }

    #[inline]
    fn face(&self) -> u8 {
        (self.meta & 0b0111) as u8
    }

    #[inline]
    fn key(&self) -> (bool, [u32; 4]) {
        (self.is_quad(), self.nodes)
    }
}

enum BoundaryError<E> {
    Mesh(MeshError),
    Callback(E),
}

impl<E> From<MeshError> for BoundaryError<E> {
    fn from(error: MeshError) -> Self {
        Self::Mesh(error)
    }
}

/// One bounded chunk of extracted surface triangles.
///
/// Indices are local to the chunk (`u32`), positions keep the dataset's
/// `f64` coordinates, and `point_ids` maps each local vertex back to the
/// dataset point index so field lookups and picking stay exact. A chunk
/// never exceeds the caller's triangle budget, which is what lets a
/// multi-million-cell dataset upload to a GPU buffer (or a wasm heap)
/// in pieces instead of as one monolithic allocation.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceChunk {
    /// Dataset point index for each local vertex, in first-use order.
    pub point_ids: Vec<u32>,
    /// Local triangle indices, three per triangle.
    pub indices: Vec<u32>,
}

/// Face tables for volume cells, as local node-index quads/triangles.
/// Hexahedron faces follow VTK node ordering.
fn volume_faces(kind: CellType) -> &'static [[usize; 4]] {
    match kind {
        CellType::Tetra | CellType::Tet10 => {
            &[[0, 2, 1, 1], [0, 1, 3, 3], [1, 2, 3, 3], [2, 0, 3, 3]]
        }
        CellType::Hexahedron => &[
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ],
        CellType::Wedge | CellType::Pri18 => &[
            [0, 2, 1, 1],
            [3, 4, 5, 5],
            [0, 1, 4, 3],
            [1, 2, 5, 4],
            [2, 0, 3, 5],
        ],
        CellType::Pyramid => &[
            [0, 3, 2, 1],
            [0, 1, 4, 4],
            [1, 2, 4, 4],
            [2, 3, 4, 4],
            [3, 0, 4, 4],
        ],
        _ => &[],
    }
}

/// Extracts boundary triangles as dataset point-index triples.
///
/// Surface cells contribute directly (quads split on the 0-2 diagonal).
/// Volume cells contribute only faces owned by a single cell, so interior
/// faces between two volume cells are culled. Face identity is the sorted
/// node set of the whole face polygon, so the culling does not depend on
/// which diagonal each owner would have chosen; surviving faces are
/// triangulated from the owning cell's node order.
/// Boundary faces are emitted in canonical node-set order for repeatability.
///
/// Cells whose node list disagrees with their cell type — exactly the cells
/// [`DataSet::validate`] rejects — are skipped, so an unvalidated dataset
/// yields a partial surface instead of panicking.
///
/// # Panics
///
/// Panics when the volume-face workspace would exceed
/// [`SurfaceExtractionLimits::default`]; the retained output itself is
/// unbounded.
#[must_use]
pub fn boundary_triangles(dataset: &DataSet) -> Vec<[u32; 3]> {
    let mut triangles = Vec::new();
    let result: Result<(), std::convert::Infallible> = visit_boundary(dataset, |_, triangle| {
        triangles.push(triangle);
        Ok(())
    });
    match result {
        Ok(()) => triangles,
        Err(never) => match never {},
    }
}

/// Extracts boundary triangles as dataset point-index triples within an explicit
/// volume-face workspace limit.
///
/// The ordering, culling, and triangulation match [`boundary_triangles`], while
/// temporary volume-face storage is bounded by
/// [`SurfaceExtractionLimits::max_face_bytes`]. Canonical hexahedral grids use
/// constant-space traversal and require zero face-record bytes.
///
/// # Errors
///
/// Returns [`MeshError::ResourceLimit`] or [`MeshError::Allocation`] if the
/// volume-face workspace exceeds `limits` or cannot be reserved.
pub fn boundary_triangles_with_limits(
    dataset: ValidatedDataSet<'_>,
    limits: SurfaceExtractionLimits,
) -> Result<Vec<[u32; 3]>, MeshError> {
    let mut triangles = Vec::new();
    visit_boundary_with_limits(
        dataset.as_dataset(),
        limits.max_face_bytes,
        |_, triangle| {
            triangles.push(triangle);
            Ok::<(), MeshError>(())
        },
    )
    .map_err(|error| match error {
        BoundaryError::Mesh(error) | BoundaryError::Callback(error) => error,
    })?;
    Ok(triangles)
}

/// Face-workspace bound for the legacy infallible entry points.
///
/// Legacy signatures cannot return workspace errors, so they run under the
/// [`SurfaceExtractionLimits::default`] bound and panic when a dataset needs
/// more; new callers should select the explicitly limited API instead.
fn legacy_max_face_bytes() -> u64 {
    SurfaceExtractionLimits::default().max_face_bytes
}

fn visit_boundary<E>(
    dataset: &DataSet,
    visit: impl FnMut(usize, [u32; 3]) -> Result<(), E>,
) -> Result<(), E> {
    match visit_boundary_with_limits(dataset, legacy_max_face_bytes(), visit) {
        Ok(()) => Ok(()),
        Err(BoundaryError::Callback(error)) => Err(error),
        Err(BoundaryError::Mesh(error)) => panic!("surface extraction failed: {error}"),
    }
}

fn face_workspace(dataset: &DataSet, max_bytes: u64) -> Result<usize, MeshError> {
    let address_limit = (isize::MAX as u64).min(max_bytes);
    let capacity = dataset.cells.types.iter().try_fold(0usize, |count, &kind| {
        count.checked_add(volume_faces(kind).len())
    });
    let bytes = capacity.and_then(|n| n.checked_mul(size_of::<FaceRecord>()));
    let requested = bytes.map_or(u64::MAX, |n| n as u64);
    if requested > address_limit || capacity.is_none() || bytes.is_none() {
        return Err(MeshError::ResourceLimit {
            resource: "surface face workspace bytes",
            requested,
            limit: address_limit,
        });
    }
    Ok(capacity.expect("checked face count"))
}

fn visit_boundary_with_limits<E>(
    dataset: &DataSet,
    max_face_bytes: u64,
    visit: impl FnMut(usize, [u32; 3]) -> Result<(), E>,
) -> Result<(), BoundaryError<E>> {
    visit_boundary_with_grid(
        dataset,
        max_face_bytes,
        CanonicalHexGrid::detect(dataset),
        visit,
    )
}

fn visit_boundary_with_grid<E>(
    dataset: &DataSet,
    max_face_bytes: u64,
    grid: Option<CanonicalHexGrid>,
    mut visit: impl FnMut(usize, [u32; 3]) -> Result<(), E>,
) -> Result<(), BoundaryError<E>> {
    if let Some(grid) = grid {
        return grid
            .visit(|cell, face| visit_face(dataset, cell, usize::from(face), &mut visit))
            .map_err(BoundaryError::Callback);
    }
    let capacity = face_workspace(dataset, max_face_bytes)?;
    let mut faces = Vec::<FaceRecord>::new();
    faces
        .try_reserve_exact(capacity)
        .map_err(|_| MeshError::Allocation {
            bytes: capacity as u64 * size_of::<FaceRecord>() as u64,
        })?;
    for cell in 0..dataset.cell_count() {
        let Some(nodes) = dataset.cells.cell(cell) else {
            continue;
        };
        let kind = dataset.cells.types[cell];
        // Unvalidated datasets can carry cells whose node list disagrees with
        // their type — exactly what DataSet::validate rejects. Skip those
        // cells instead of panicking: a zero-node surface cell underflows
        // the fan below (`nodes.len() - 1`), and a short volume cell indexes
        // past its node list inside Face::new.
        let malformed = match kind {
            CellType::Polygon => nodes.len() < 3,
            _ => nodes.len() != kind.node_count(),
        };
        if malformed {
            continue;
        }
        match kind {
            CellType::Triangle | CellType::Quad | CellType::Polygon => {
                for i in 1..nodes.len() - 1 {
                    visit(cell, [nodes[0], nodes[i], nodes[i + 1]])
                        .map_err(BoundaryError::Callback)?;
                }
            }
            CellType::Tri6 => {
                for tri in [[0, 3, 5], [3, 1, 4], [5, 4, 2], [3, 4, 5]] {
                    visit(cell, tri.map(|i| nodes[i])).map_err(BoundaryError::Callback)?;
                }
            }
            CellType::Quad8 => {
                for tri in [
                    [0, 4, 7],
                    [4, 1, 5],
                    [5, 2, 6],
                    [6, 3, 7],
                    [4, 5, 7],
                    [5, 6, 7],
                ] {
                    visit(cell, tri.map(|i| nodes[i])).map_err(BoundaryError::Callback)?;
                }
            }
            CellType::Quad9 => {
                for tri in [
                    [0, 4, 8],
                    [4, 1, 5],
                    [4, 5, 8],
                    [8, 5, 2],
                    [8, 2, 6],
                    [7, 8, 6],
                    [7, 6, 3],
                    [0, 8, 7],
                ] {
                    visit(cell, tri.map(|i| nodes[i])).map_err(BoundaryError::Callback)?;
                }
            }
            CellType::Tetra
            | CellType::Hexahedron
            | CellType::Wedge
            | CellType::Pyramid
            | CellType::Tet10
            | CellType::Pri18 => {
                for (face_index, face) in volume_faces(kind).iter().enumerate() {
                    if let Some(polygon) = Face::new(nodes, face) {
                        let (sorted, is_quad) = polygon.sorted_nodes();
                        faces.push(FaceRecord::new(sorted, is_quad, cell, face_index as u8));
                    }
                }
            }
            CellType::Vertex | CellType::Line => {}
        }
    }
    // In-place sorting avoids a map plus a second surviving-face allocation.
    // Equal keys are all interior/nonmanifold, irrespective of multiplicity.
    faces.sort_unstable_by_key(FaceRecord::key);
    let mut start = 0;
    while start < faces.len() {
        let start_key = faces[start].key();
        let mut end = start + 1;
        while end < faces.len() && faces[end].key() == start_key {
            end += 1;
        }
        if end == start + 1 {
            let record = &faces[start];
            visit_face(
                dataset,
                record.cell(),
                usize::from(record.face()),
                &mut visit,
            )
            .map_err(BoundaryError::Callback)?;
        }
        start = end;
    }
    Ok(())
}

// Independent previous implementation is retained only as an exact test oracle.
#[cfg(test)]
fn visit_general_boundary<E>(
    dataset: &DataSet,
    mut visit: impl FnMut(usize, [u32; 3]) -> Result<(), E>,
) -> Result<(), E> {
    // Keep the source owner rather than copying its polygon. Reconstruct only
    // surviving boundary faces; the map entry is no larger than the old one.
    let mut faces: HashMap<[u32; 5], Option<FaceOwner>> = HashMap::new();
    for cell in 0..dataset.cell_count() {
        let Some(nodes) = dataset.cells.cell(cell) else {
            continue;
        };
        let kind = dataset.cells.types[cell];
        match kind {
            CellType::Triangle => {
                visit(cell, [nodes[0], nodes[1], nodes[2]])?;
            }
            CellType::Quad => {
                visit(cell, [nodes[0], nodes[1], nodes[2]])?;
                visit(cell, [nodes[0], nodes[2], nodes[3]])?;
            }
            CellType::Polygon => {
                // Fan triangulation around the first node.
                for i in 1..nodes.len() - 1 {
                    visit(cell, [nodes[0], nodes[i], nodes[i + 1]])?;
                }
            }
            CellType::Tri6 => {
                for tri in [[0, 3, 5], [3, 1, 4], [5, 4, 2], [3, 4, 5]] {
                    visit(cell, tri.map(|i| nodes[i]))?;
                }
            }
            CellType::Quad8 => {
                for tri in [
                    [0, 4, 7],
                    [4, 1, 5],
                    [5, 2, 6],
                    [6, 3, 7],
                    [4, 5, 7],
                    [5, 6, 7],
                ] {
                    visit(cell, tri.map(|i| nodes[i]))?;
                }
            }
            CellType::Quad9 => {
                for tri in [
                    [0, 4, 8],
                    [4, 1, 5],
                    [4, 5, 8],
                    [8, 5, 2],
                    [8, 2, 6],
                    [7, 8, 6],
                    [7, 6, 3],
                    [0, 8, 7],
                ] {
                    visit(cell, tri.map(|i| nodes[i]))?;
                }
            }
            CellType::Tetra
            | CellType::Hexahedron
            | CellType::Wedge
            | CellType::Pyramid
            | CellType::Tet10
            | CellType::Pri18 => {
                for (face_index, face) in volume_faces(kind).iter().enumerate() {
                    // Triangular faces are stored with a repeated last node.
                    let Some(polygon) = Face::new(nodes, face) else {
                        continue;
                    };
                    match faces.entry(polygon.key()) {
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert(Some(FaceOwner {
                                cell: NonZeroUsize::new(cell + 1).expect("one-based cell index"),
                                face: face_index as u8,
                            }));
                        }
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            entry.insert(None);
                        }
                    }
                }
            }
            CellType::Vertex | CellType::Line => {}
        }
    }
    let mut boundary: Vec<_> = faces
        .into_iter()
        .filter_map(|(key, owner)| owner.map(|owner| (key, owner)))
        .collect();
    boundary.sort_unstable_by_key(|(key, _)| *key);
    for (_, owner) in boundary {
        visit_face(
            dataset,
            owner.cell.get() - 1,
            usize::from(owner.face),
            &mut visit,
        )?;
    }
    Ok(())
}

fn visit_face<E>(
    dataset: &DataSet,
    cell: usize,
    face: usize,
    visit: &mut impl FnMut(usize, [u32; 3]) -> Result<(), E>,
) -> Result<(), E> {
    let nodes = dataset.cells.cell(cell).expect("boundary owner cell");
    let face = &volume_faces(dataset.cells.types[cell])[face];
    let polygon = Face::new(nodes, face).expect("surviving nondegenerate face");
    let nodes = polygon.nodes;
    visit(cell, [nodes[0], nodes[1], nodes[2]])?;
    if polygon.len.get() == 4 {
        visit(cell, [nodes[0], nodes[2], nodes[3]])?;
    }
    Ok(())
}

/// Visits surface chunks with each triangle's source cell index.
///
/// `cell_ids[i]` owns the triangle at `chunk.indices[i * 3..i * 3 + 3]`.
/// The cell IDs are borrowed only during the callback. Ordering and face culling
/// match [`boundary_triangles`]. No full triangle array is constructed.
/// Chunk indices remain representable as u32. Source geometry stays immutable.
/// This legacy API runs under the [`SurfaceExtractionLimits::default`]
/// face-workspace bound; prefer [`try_for_each_surface_chunk_with_limits`]
/// for constrained or untrusted input.
///
/// # Errors
///
/// Returns the first callback error and stops visiting immediately.
///
/// # Panics
///
/// Panics when `max_triangles` is zero, when the default face-workspace
/// bound is exceeded, or when surface storage cannot be allocated.
pub fn try_for_each_surface_chunk<E>(
    dataset: ValidatedDataSet<'_>,
    max_triangles: usize,
    visit: impl FnMut(SurfaceChunk, &[usize]) -> Result<(), E>,
) -> Result<(), E> {
    match visit_chunks_with_limits(
        dataset.as_dataset(),
        max_triangles,
        legacy_max_face_bytes(),
        true,
        visit,
    ) {
        Ok(()) => Ok(()),
        Err(BoundaryError::Callback(error)) => Err(error),
        Err(BoundaryError::Mesh(error)) => panic!("surface extraction failed: {error}"),
    }
}

/// Visits surface chunks within an explicit volume-face workspace limit.
///
/// The same ordering, ownership and chunk sizing as
/// [`try_for_each_surface_chunk`] apply. General volume meshes preflight all
/// face-record bytes before allocating the workspace or invoking callbacks.
/// Verified canonical grids use constant-space cursors and no face records.
/// Direct surface cells need no face records. Limits exclude output retained by
/// callbacks and the chunk's vectors/remapping table; triangle caps bound their
/// element counts separately. When a complete canonical boundary fits one chunk,
/// its remapping table uses four bytes per boundary point. Allocation is checked
/// before callbacks. Callbacks can stop traversal, including canonical
/// traversal, with their first error.
///
/// # Errors
///
/// Returns workspace/address limits, failed face/remapping reservation or the first
/// callback error. `E` must convert a [`MeshError`] for resource failures.
///
/// # Panics
///
/// Panics when `max_triangles` is zero.
pub fn try_for_each_surface_chunk_with_limits<E: From<MeshError>>(
    dataset: ValidatedDataSet<'_>,
    max_triangles: usize,
    limits: SurfaceExtractionLimits,
    visit: impl FnMut(SurfaceChunk, &[usize]) -> Result<(), E>,
) -> Result<(), E> {
    visit_chunks_with_limits(
        dataset.as_dataset(),
        max_triangles,
        limits.max_face_bytes,
        true,
        visit,
    )
    .map_err(|error| match error {
        BoundaryError::Mesh(error) => E::from(error),
        BoundaryError::Callback(error) => error,
    })
}

fn visit_chunks_with_limits<E>(
    dataset: &DataSet,
    max_triangles: usize,
    max_face_bytes: u64,
    record_owners: bool,
    visit: impl FnMut(SurfaceChunk, &[usize]) -> Result<(), E>,
) -> Result<(), BoundaryError<E>> {
    let grid = CanonicalHexGrid::detect(dataset);
    let mut chunks = ChunkBuilder::new(dataset, grid, max_triangles, record_owners, visit);
    if let Some(local) = PointRemap::for_grid(grid, chunks.max_triangles)? {
        chunks.local = local;
    }
    visit_boundary_with_grid(dataset, max_face_bytes, grid, |cell, triangle| {
        chunks.push(cell, triangle)
    })?;
    chunks.finish().map_err(BoundaryError::Callback)
}

const MAX_PREALLOC_TRIANGLES: usize = 65_536;

#[derive(Default)]
struct PointHasher {
    hash: u64,
}

impl Hasher for PointHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.hash =
                (self.hash.rotate_left(5) ^ u64::from(byte)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        // Mix upper bits into low bits so power-of-2 grid strides (nx, plane)
        // do not cluster in hashbrown's low-bit bucket selection.
        let mixed = u64::from(i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.hash = mixed ^ (mixed >> 32);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

type FastPointMap = HashMap<u32, u32, BuildHasherDefault<PointHasher>>;

enum PointRemap {
    Hash(FastPointMap),
    Boundary {
        grid: CanonicalHexGrid,
        slots: Vec<u32>,
    },
}

impl PointRemap {
    fn for_grid(
        grid: Option<CanonicalHexGrid>,
        max_triangles: usize,
    ) -> Result<Option<Self>, MeshError> {
        let Some((grid, count)) =
            grid.and_then(|g| g.single_chunk_points(max_triangles).map(|n| (g, n)))
        else {
            return Ok(None);
        };
        let requested = (count as u64).saturating_mul(size_of::<u32>() as u64);
        if requested > isize::MAX as u64 {
            return Err(MeshError::ResourceLimit {
                resource: "surface boundary remap bytes",
                requested,
                limit: isize::MAX as u64,
            });
        }
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(count)
            .map_err(|_| MeshError::Allocation { bytes: requested })?;
        // Local IDs never reach this sentinel: the chunk cap bounds all three
        // triangle corners below u32::MAX. Ordinals do not define output order.
        slots.resize(count, u32::MAX);
        Ok(Some(Self::Boundary { grid, slots }))
    }

    fn clear(&mut self) {
        match self {
            Self::Hash(local) => local.clear(),
            Self::Boundary { slots, .. } => slots.fill(u32::MAX),
        }
    }
}

struct ChunkBuilder<F> {
    max_triangles: usize,
    point_count: usize,
    remaining_triangles: Option<usize>,
    upper_bound_triangles: usize,
    record_owners: bool,
    triangle_count: usize,
    local: PointRemap,
    point_ids: Vec<u32>,
    indices: Vec<u32>,
    cell_ids: Vec<usize>,
    visit: F,
}

impl<F> ChunkBuilder<F> {
    fn new(
        dataset: &DataSet,
        grid: Option<CanonicalHexGrid>,
        max_triangles: usize,
        record_owners: bool,
        visit: F,
    ) -> Self {
        assert!(max_triangles > 0, "max_triangles must be at least 1");
        Self {
            max_triangles: max_triangles.min(u32::MAX as usize / 3),
            point_count: dataset.point_count(),
            remaining_triangles: grid.map(CanonicalHexGrid::total_triangles),
            upper_bound_triangles: dataset.cells.connectivity.len().saturating_mul(2),
            record_owners,
            triangle_count: 0,
            local: PointRemap::Hash(FastPointMap::default()),
            point_ids: Vec::new(),
            indices: Vec::new(),
            cell_ids: Vec::new(),
            visit,
        }
    }

    fn reserve_for_chunk(&mut self) {
        let chunk_tris = match (&self.local, self.remaining_triangles) {
            (PointRemap::Boundary { .. }, Some(rem)) => rem.min(self.max_triangles),
            (_, Some(rem)) => rem.min(self.max_triangles).min(MAX_PREALLOC_TRIANGLES),
            (_, None) => self
                .max_triangles
                .min(self.upper_bound_triangles)
                .min(MAX_PREALLOC_TRIANGLES),
        };
        let chunk_points = match &self.local {
            PointRemap::Boundary { slots, .. } => slots.len(),
            PointRemap::Hash(_) => {
                if chunk_tris <= 32 {
                    chunk_tris.saturating_mul(3).min(self.point_count)
                } else {
                    chunk_tris.min(self.point_count)
                }
            }
        };
        self.indices.reserve_exact(chunk_tris.saturating_mul(3));
        self.point_ids.reserve(chunk_points);
        if self.record_owners && self.cell_ids.capacity() < chunk_tris {
            self.cell_ids
                .reserve_exact(chunk_tris - self.cell_ids.len());
        }
        if let PointRemap::Hash(local) = &mut self.local
            && local.capacity() < chunk_points
        {
            local.reserve(chunk_points - local.len());
        }
    }

    fn push<E>(&mut self, cell: usize, triangle: [u32; 3]) -> Result<(), E>
    where
        F: FnMut(SurfaceChunk, &[usize]) -> Result<(), E>,
    {
        if self.triangle_count == 0 {
            self.reserve_for_chunk();
        }
        match &mut self.local {
            PointRemap::Hash(local) => {
                for point in triangle {
                    let id = *local.entry(point).or_insert_with(|| {
                        let id = self.point_ids.len() as u32;
                        self.point_ids.push(point);
                        id
                    });
                    self.indices.push(id);
                }
            }
            PointRemap::Boundary { grid, slots } => {
                for point in triangle {
                    let slot =
                        &mut slots[grid.boundary_slot(point).expect("verified boundary point")];
                    if *slot == u32::MAX {
                        *slot = self.point_ids.len() as u32;
                        self.point_ids.push(point);
                    }
                    self.indices.push(*slot);
                }
            }
        }
        if self.record_owners {
            self.cell_ids.push(cell);
        }
        self.triangle_count += 1;
        if self.triangle_count == self.max_triangles {
            if let Some(rem) = &mut self.remaining_triangles {
                *rem = rem.saturating_sub(self.triangle_count);
            }
            (self.visit)(
                SurfaceChunk {
                    point_ids: std::mem::take(&mut self.point_ids),
                    indices: std::mem::take(&mut self.indices),
                },
                &self.cell_ids,
            )?;
            self.cell_ids.clear();
            self.triangle_count = 0;
            self.local.clear();
        }
        Ok(())
    }

    fn finish<E>(mut self) -> Result<(), E>
    where
        F: FnMut(SurfaceChunk, &[usize]) -> Result<(), E>,
    {
        if self.triangle_count != 0 {
            (self.visit)(
                SurfaceChunk {
                    point_ids: self.point_ids,
                    indices: self.indices,
                },
                &self.cell_ids,
            )?;
        }
        Ok(())
    }
}

/// Splits the boundary surface into chunks of at most `max_triangles` each.
///
/// Chunks are collected without a full intermediate triangle array. This legacy
/// convenience API retains all output and runs under the
/// [`SurfaceExtractionLimits::default`] face-workspace bound. Prefer
/// [`try_for_each_surface_chunk_with_limits`] for a streaming consumer.
///
/// Cells whose node list disagrees with their cell type — exactly the cells
/// [`DataSet::validate`] rejects — are skipped, so an unvalidated dataset
/// yields partial chunks instead of panicking.
///
/// # Panics
///
/// Panics when `max_triangles` is zero, when the default face-workspace
/// bound is exceeded, or when surface storage cannot be allocated.
#[must_use]
pub fn surface_chunks(dataset: &DataSet, max_triangles: usize) -> Vec<SurfaceChunk> {
    let mut output = Vec::new();
    let result = visit_chunks_with_limits(
        dataset,
        max_triangles,
        legacy_max_face_bytes(),
        false,
        |chunk, _: &[usize]| {
            output.push(chunk);
            Ok::<(), std::convert::Infallible>(())
        },
    );
    match result {
        Ok(()) => output,
        Err(BoundaryError::Mesh(error)) => panic!("surface extraction failed: {error}"),
        Err(BoundaryError::Callback(never)) => match never {},
    }
}

/// Collects surface chunks with a volume-face workspace limit.
///
/// Unlike the streaming visitor, this retains all chunks. The limit covers only
/// temporary face records, as described by [`SurfaceExtractionLimits`]. No
/// per-triangle source-cell array or full intermediate triangle array is built.
///
/// # Errors
///
/// Returns workspace/address limits or failed face/remapping reservation.
///
/// # Panics
///
/// Panics when `max_triangles` is zero.
pub fn surface_chunks_with_limits(
    dataset: ValidatedDataSet<'_>,
    max_triangles: usize,
    limits: SurfaceExtractionLimits,
) -> Result<Vec<SurfaceChunk>, MeshError> {
    let mut output = Vec::new();
    visit_chunks_with_limits(
        dataset.as_dataset(),
        max_triangles,
        limits.max_face_bytes,
        false,
        |chunk, _: &[usize]| {
            output.push(chunk);
            Ok::<(), MeshError>(())
        },
    )
    .map_err(|error| match error {
        BoundaryError::Mesh(error) | BoundaryError::Callback(error) => error,
    })?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::Cells;

    #[test]
    fn canonical_point_remapping_preserves_independent_first_encounter_order() {
        for dims in [
            [2, 2, 2],
            [2, 3, 7],
            [5, 2, 4],
            [4, 5, 2],
            [3, 4, 5],
            [6; 3],
        ] {
            let mut dataset =
                DataSet::structured_grid("mapping", dims, [0.0; 3], [1.0; 3]).unwrap();
            // Topological proof must remain valid for arbitrary curvilinear positions.
            for p in std::sync::Arc::make_mut(&mut dataset.positions) {
                *p = [p[0] + p[1] * p[2], p[1] - p[0], p[2] + p[0] * p[0]];
            }
            let mut reference = Vec::new();
            visit_general_boundary(&dataset, |owner, triangle| {
                reference.push((owner, triangle));
                Ok::<_, MeshError>(())
            })
            .unwrap();
            let count = reference.len();
            for cap in [1, 2, 11, count - 1, count, count + 1, usize::MAX] {
                let expected: Vec<_> = reference
                    .chunks(cap)
                    .map(|part| {
                        let mut point_ids = Vec::new();
                        let mut indices = Vec::new();
                        let mut owners = Vec::new();
                        for &(owner, triangle) in part {
                            owners.push(owner);
                            for point in triangle {
                                let local = point_ids
                                    .iter()
                                    .position(|p| *p == point)
                                    .unwrap_or_else(|| {
                                        point_ids.push(point);
                                        point_ids.len() - 1
                                    });
                                indices.push(local as u32);
                            }
                        }
                        (SurfaceChunk { point_ids, indices }, owners)
                    })
                    .collect();
                let mut actual = Vec::new();
                try_for_each_surface_chunk_with_limits(
                    dataset.validated().unwrap(),
                    cap,
                    SurfaceExtractionLimits { max_face_bytes: 0 },
                    |chunk, owners| {
                        actual.push((chunk, owners.to_vec()));
                        Ok::<_, MeshError>(())
                    },
                )
                .unwrap();
                assert_eq!(actual, expected, "{dims:?}, cap {cap}");
                let expected_chunks: Vec<_> =
                    expected.into_iter().map(|(chunk, _)| chunk).collect();
                assert_eq!(
                    surface_chunks_with_limits(
                        dataset.validated().unwrap(),
                        cap,
                        SurfaceExtractionLimits { max_face_bytes: 0 }
                    )
                    .unwrap(),
                    expected_chunks
                );
                assert_eq!(surface_chunks(&dataset, cap), expected_chunks);
            }
        }
    }

    #[test]
    fn boundary_remap_selection_is_limited_to_one_complete_chunk() {
        let dataset = DataSet::structured_grid("selection", [4; 3], [0.0; 3], [1.0; 3]).unwrap();
        let grid = CanonicalHexGrid::detect(&dataset).unwrap();
        let triangles = 6 * 2 * 3 * 3;
        assert!(
            PointRemap::for_grid(Some(grid), triangles - 1)
                .unwrap()
                .is_none()
        );
        assert!(PointRemap::for_grid(None, triangles).unwrap().is_none());
        let Some(PointRemap::Boundary { slots, .. }) =
            PointRemap::for_grid(Some(grid), triangles).unwrap()
        else {
            panic!("complete boundary should use compact slots")
        };
        assert_eq!(slots.len(), 4usize.pow(3) - 2usize.pow(3));
        assert!(slots.iter().all(|&v| v == u32::MAX));
        let mut calls = 0;
        let result = try_for_each_surface_chunk_with_limits(
            dataset.validated().unwrap(),
            triangles,
            SurfaceExtractionLimits { max_face_bytes: 0 },
            |_, owners| {
                calls += 1;
                assert_eq!(owners.len(), triangles);
                Err(MeshError::Allocation { bytes: 123 })
            },
        );
        assert_eq!(result, Err(MeshError::Allocation { bytes: 123 }));
        assert_eq!(calls, 1);
    }

    #[test]
    fn face_record_budget_boundary_is_checked_before_reservation() {
        let dataset = DataSet::new(
            "tet",
            vec![[0.0; 3]; 4],
            Cells::from_cells(&[(CellType::Tetra, &[0, 1, 2, 3])]),
        );
        let bytes = 4 * size_of::<FaceRecord>() as u64;
        assert_eq!(face_workspace(&dataset, bytes).unwrap(), 4);
        assert_eq!(
            face_workspace(&dataset, bytes - 1),
            Err(MeshError::ResourceLimit {
                resource: "surface face workspace bytes",
                requested: bytes,
                limit: bytes - 1,
            })
        );
        assert!(size_of::<FaceRecord>() <= 32);
    }

    #[test]
    fn legacy_face_bound_trips_before_reservation() {
        // Enough hexahedra that face records alone exceed the legacy bound;
        // face_workspace reads only cell types, so no real geometry is needed.
        let bound = legacy_max_face_bytes();
        let per_hex = 6 * size_of::<FaceRecord>() as u64;
        let cells = (bound / per_hex + 1) as usize;
        let dataset = DataSet::new(
            "oversized",
            vec![[0.0; 3]; 1],
            Cells {
                types: vec![CellType::Hexahedron; cells].into(),
                offsets: vec![0; cells + 1].into(),
                connectivity: Vec::new().into(),
            },
        );
        assert_eq!(
            face_workspace(&dataset, bound),
            Err(MeshError::ResourceLimit {
                resource: "surface face workspace bytes",
                requested: cells as u64 * per_hex,
                limit: bound,
            })
        );
    }

    #[test]
    fn canonical_grids_match_general_face_order_owners_and_winding() {
        for nx in 2..=6 {
            for ny in 2..=6 {
                for nz in 2..=6 {
                    let dims = [nx, ny, nz];
                    let dataset = DataSet::structured_grid(
                        "grid",
                        dims,
                        [1e12, -2.0, 0.25],
                        [-0.5, 1.25, 0.75],
                    )
                    .unwrap();
                    assert!(
                        crate::structured_boundary::CanonicalHexGrid::detect(&dataset).is_some()
                    );
                    let mut expected = Vec::new();
                    visit_general_boundary(&dataset, |cell, tri| {
                        expected.push((cell, tri));
                        Ok::<(), ()>(())
                    })
                    .unwrap();
                    let mut actual = Vec::new();
                    visit_boundary(&dataset, |cell, tri| {
                        actual.push((cell, tri));
                        Ok::<(), ()>(())
                    })
                    .unwrap();
                    assert_eq!(
                        actual.len(),
                        4 * ((nx - 1) * (ny - 1) + (nx - 1) * (nz - 1) + (ny - 1) * (nz - 1))
                    );
                    assert_eq!(
                        actual, expected,
                        "owner, order or winding differs for {dims:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn edited_or_reordered_grids_use_the_general_boundary_contract() {
        let original = DataSet::structured_grid("grid", [3, 4, 5], [0.0; 3], [1.0; 3]).unwrap();
        for edit in 0..4 {
            let mut dataset = original.clone();
            let nodes = std::sync::Arc::make_mut(&mut dataset.cells.connectivity);
            match edit {
                0 => {
                    let first: [u32; 8] = nodes[..8].try_into().unwrap();
                    let last = nodes.len() - 8;
                    nodes.copy_within(last..last + 8, 0);
                    nodes[last..last + 8].copy_from_slice(&first);
                }
                1 => {
                    let last = nodes.len() - 8;
                    nodes[last..last + 4].rotate_left(1);
                    nodes[last + 4..].rotate_left(1);
                }
                2 => {
                    nodes[nodes.len() - 1] = nodes[nodes.len() - 2];
                }
                _ => {
                    let mut positions = dataset.positions.to_vec();
                    positions.push([100.0; 3]);
                    dataset.positions = positions.into();
                }
            }
            dataset.validate().unwrap();
            assert!(crate::structured_boundary::CanonicalHexGrid::detect(&dataset).is_none());
            let mut expected = Vec::new();
            visit_general_boundary(&dataset, |cell, tri| {
                expected.push((cell, tri));
                Ok::<(), ()>(())
            })
            .unwrap();
            let mut actual = Vec::new();
            visit_boundary(&dataset, |cell, tri| {
                actual.push((cell, tri));
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(actual, expected, "fallback differs for edit {edit}");
        }
    }

    #[test]
    fn thin_grids_preserve_canonical_order_at_long_row_and_plane_boundaries() {
        for dims in [
            [2, 2, 257],
            [2, 257, 2],
            [257, 2, 2],
            [2, 3, 257],
            [31, 2, 7],
            [2, 31, 7],
        ] {
            let dataset = DataSet::structured_grid("thin", dims, [0.0; 3], [1.0; 3]).unwrap();
            let mut expected = Vec::new();
            visit_general_boundary(&dataset, |cell, tri| {
                expected.push((cell, tri));
                Ok::<(), ()>(())
            })
            .unwrap();
            let mut actual = Vec::new();
            visit_boundary(&dataset, |cell, tri| {
                actual.push((cell, tri));
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(actual, expected, "thin grid differs for {dims:?}");
        }
    }

    #[test]
    fn structured_boundary_visit_stops_on_the_first_callback_error() {
        let dataset = DataSet::structured_grid("grid", [4, 5, 6], [0.0; 3], [1.0; 3]).unwrap();
        let mut visits = 0;
        let result = visit_boundary(&dataset, |_, _| {
            visits += 1;
            Err("stop")
        });
        assert_eq!(result, Err("stop"));
        assert_eq!(visits, 1);
    }

    #[test]
    fn owned_chunks_keep_exact_surface_and_volume_cell_ids() {
        let volume = DataSet::structured_grid("pair", [3, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        for budget in [1, 3, usize::MAX] {
            let mut got = Vec::new();
            let mut counts = [0usize; 2];
            try_for_each_surface_chunk(volume.validated().unwrap(), budget, |chunk, owners| {
                assert_eq!(chunk.indices.len(), owners.len() * 3);
                assert!(owners.len() <= budget);
                for (tri, &cell) in chunk.indices.as_chunks::<3>().0.iter().zip(owners) {
                    let global = tri.map(|i| chunk.point_ids[i as usize]);
                    let xs = global.map(|i| volume.positions[i as usize][0]);
                    assert!(!xs.iter().all(|&x| x == 1.0), "interior face leaked");
                    let expected = usize::from(xs.iter().all(|&x| x >= 1.0));
                    assert_eq!(cell, expected);
                    counts[cell] += 1;
                    got.push(global);
                }
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(got, boundary_triangles(&volume));
            assert_eq!(counts, [10, 10]);
        }
        let surface = DataSet::new(
            "mixed",
            vec![[0.0; 3]; 5],
            Cells::from_cells(&[
                (CellType::Line, &[0, 1]),
                (CellType::Vertex, &[0]),
                (CellType::Triangle, &[0, 1, 2]),
                (CellType::Quad, &[0, 1, 2, 3]),
                (CellType::Polygon, &[0, 1, 2, 3, 4]),
            ]),
        );
        let mut cells = Vec::new();
        try_for_each_surface_chunk(surface.validated().unwrap(), 2, |_, owners| {
            cells.extend_from_slice(owners);
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(cells, [2, 3, 3, 4, 4, 4]);
    }

    #[test]
    fn every_volume_face_retains_its_owner_without_larger_map_entries() {
        let dataset = DataSet::new(
            "types",
            vec![[0.0; 3]; 23],
            Cells::from_cells(&[
                (CellType::Tetra, &[0, 1, 2, 3]),
                (CellType::Wedge, &[4, 5, 6, 7, 8, 9]),
                (CellType::Pyramid, &[10, 11, 12, 13, 14]),
                (CellType::Hexahedron, &[15, 16, 17, 18, 19, 20, 21, 22]),
            ]),
        );
        dataset.validate().unwrap();
        let mut counts = [0usize; 4];
        let mut got = Vec::new();
        try_for_each_surface_chunk(dataset.validated().unwrap(), 7, |chunk, owners| {
            for (tri, &cell) in chunk.indices.as_chunks::<3>().0.iter().zip(owners) {
                let global = tri.map(|i| chunk.point_ids[i as usize]);
                assert!(
                    global
                        .iter()
                        .all(|id| dataset.cells.cell(cell).unwrap().contains(id))
                );
                counts[cell] += 1;
                got.push(global);
            }
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(counts, [4, 8, 6, 12]);
        assert_eq!(got, boundary_triangles(&dataset));
        assert!(
            size_of::<([u32; 5], Option<FaceOwner>)>() <= size_of::<([u32; 5], Option<Face>)>()
        );
    }

    #[test]
    fn owned_chunk_callback_error_stops_visiting() {
        let dataset = DataSet::structured_grid("pair", [3, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        let mut calls = 0;
        let result = try_for_each_surface_chunk(dataset.validated().unwrap(), 1, |_, _| {
            calls += 1;
            Err("stop")
        });
        assert_eq!(result, Err("stop"));
        assert_eq!(calls, 1);
    }

    #[test]
    fn single_hexahedron_has_twelve_boundary_triangles() {
        let ds = DataSet::structured_grid("g", [2, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        assert_eq!(boundary_triangles(&ds).len(), 12);
    }

    #[test]
    fn two_hexahedra_cull_the_shared_face() {
        let ds = DataSet::structured_grid("g", [3, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        // Boundary quads: 2*6 - 2 for the culled shared face = 10 quads = 20 triangles.
        assert_eq!(boundary_triangles(&ds).len(), 20);
    }

    #[test]
    fn chunks_respect_budget_and_round_trip_points() {
        let ds = DataSet::structured_grid("g", [5, 5, 5], [0.0; 3], [1.0; 3]).unwrap();
        let total = boundary_triangles(&ds).len();
        let chunks = surface_chunks(&ds, 10);
        assert!(chunks.iter().all(|c| c.indices.len() / 3 <= 10));
        assert_eq!(
            chunks.iter().map(|c| c.indices.len() / 3).sum::<usize>(),
            total
        );
        for chunk in &chunks {
            for &local in &chunk.indices {
                assert!((local as usize) < chunk.point_ids.len());
            }
        }
        let _ = Cells::triangles(&[[0, 1, 2]]);
    }

    #[test]
    fn extraction_is_deterministic_and_tetra_shared_faces_are_culled() {
        let dataset = DataSet::structured_grid("g", [8; 3], [0.0; 3], [1.0; 3]).unwrap();
        let expected = boundary_triangles(&dataset);
        for _ in 0..4 {
            assert_eq!(boundary_triangles(&dataset), expected);
        }
        let tetrahedra = DataSet::new(
            "tets",
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ],
            Cells::from_cells(&[
                (CellType::Tetra, &[0, 1, 2, 3]),
                (CellType::Tetra, &[0, 2, 1, 4]),
            ]),
        );
        tetrahedra.validate().unwrap();
        assert_eq!(boundary_triangles(&tetrahedra).len(), 6);
    }

    #[test]
    fn face_arity_is_part_of_identity_and_optional_storage_stays_compact() {
        let triangle = Face::new(&[0, 1, 2], &[0, 1, 2, 2]).unwrap();
        let quad = Face::new(&[0, 1, 2, u32::MAX], &[0, 1, 2, 3]).unwrap();
        assert_ne!(triangle.key(), quad.key());
        assert_eq!(
            std::mem::size_of::<Face>(),
            std::mem::size_of::<Option<Face>>()
        );
    }

    #[test]
    fn boundary_triangles_skip_zero_node_surface_cells() {
        // Unvalidated datasets can carry a Polygon with no nodes: the fan
        // `1..nodes.len() - 1` underflows (debug) or wraps into an
        // out-of-bounds `nodes[0]` (release). The valid Triangle beside it
        // is the positive control proving the extraction actually ran.
        let dataset = DataSet::new(
            "malformed-surface",
            vec![[0.0; 3]; 3],
            Cells::from_cells(&[(CellType::Polygon, &[]), (CellType::Triangle, &[0, 1, 2])]),
        );
        assert_eq!(boundary_triangles(&dataset), [[0, 1, 2]]);
    }

    #[test]
    fn boundary_triangles_skip_wrong_arity_volume_cells() {
        // A Tetra declared with three nodes indexes nodes[3] out of bounds
        // inside Face::new. The valid tetra's four faces are the control.
        let dataset = DataSet::new(
            "malformed-volume",
            vec![[0.0; 3]; 7],
            Cells::from_cells(&[(CellType::Tetra, &[4, 5, 6]), (CellType::Tetra, &[0, 1, 2, 3])]),
        );
        let triangles = boundary_triangles(&dataset);
        assert_eq!(triangles.len(), 4);
        assert!(
            triangles
                .iter()
                .flat_map(|tri| tri.iter())
                .all(|&node| node <= 3),
            "malformed cell leaked a node: {triangles:?}"
        );
    }

    #[test]
    fn surface_chunks_skip_malformed_cells_without_panic() {
        // The same malformed fixtures through the chunking entry point;
        // the chunk total must match the legacy entry point's output.
        let surface = DataSet::new(
            "malformed-surface",
            vec![[0.0; 3]; 3],
            Cells::from_cells(&[(CellType::Polygon, &[]), (CellType::Triangle, &[0, 1, 2])]),
        );
        let chunks = surface_chunks(&surface, 10);
        assert_eq!(chunks.iter().map(|c| c.indices.len() / 3).sum::<usize>(), 1);
        let volume = DataSet::new(
            "malformed-volume",
            vec![[0.0; 3]; 7],
            Cells::from_cells(&[(CellType::Tetra, &[4, 5, 6]), (CellType::Tetra, &[0, 1, 2, 3])]),
        );
        let chunks = surface_chunks(&volume, 10);
        assert_eq!(
            chunks.iter().map(|c| c.indices.len() / 3).sum::<usize>(),
            boundary_triangles(&volume).len()
        );
    }

    #[test]
    fn face_record_packing_and_sorting_network_match_reference_keys() {
        assert_eq!(size_of::<FaceRecord>(), 24);
        // Check all 6 permutations of 3 nodes and all 24 permutations of 4 nodes.
        let tri_vals = [10u32, 30, 20];
        for i in 0..3 {
            for j in 0..3 {
                if j == i {
                    continue;
                }
                let k = 3 - i - j;
                let nodes = [tri_vals[i], tri_vals[j], tri_vals[k]];
                let face = Face::new(&nodes, &[0, 1, 2, 2]).unwrap();
                let (sorted, is_quad) = face.sorted_nodes();
                assert!(!is_quad);
                let ref_key = face.key();
                assert_eq!(ref_key[0], 3);
                assert_eq!(sorted, [ref_key[1], ref_key[2], ref_key[3], ref_key[4]]);
            }
        }
        let quad_vals = [5u32, u32::MAX, 1, 99];
        for i in 0..4 {
            for j in 0..4 {
                if j == i {
                    continue;
                }
                for k in 0..4 {
                    if k == i || k == j {
                        continue;
                    }
                    let l = 6 - i - j - k;
                    let nodes = [quad_vals[i], quad_vals[j], quad_vals[k], quad_vals[l]];
                    let face = Face::new(&nodes, &[0, 1, 2, 3]).unwrap();
                    let (sorted, is_quad) = face.sorted_nodes();
                    assert!(is_quad);
                    let ref_key = face.key();
                    assert_eq!(ref_key[0], 4);
                    assert_eq!(sorted, [ref_key[1], ref_key[2], ref_key[3], ref_key[4]]);
                }
            }
        }
        for (cell, face_idx, is_quad) in [
            (0usize, 0u8, false),
            (123_456, 5, true),
            ((1usize << 30) + 7, 3, false),
        ] {
            let record = FaceRecord::new([1, 2, 3, 4], is_quad, cell, face_idx);
            assert_eq!(record.cell(), cell);
            assert_eq!(record.face(), face_idx);
            assert_eq!(record.is_quad(), is_quad);
        }
    }

    #[test]
    fn boundary_triangles_with_limits_enforces_workspace_budget() {
        let tet = DataSet::new(
            "tet",
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            Cells::from_cells(&[(CellType::Tetra, &[0, 1, 2, 3])]),
        );
        let validated_tet = tet.validated().unwrap();
        let exact_bytes = 4 * size_of::<FaceRecord>() as u64;
        assert_eq!(
            boundary_triangles_with_limits(
                validated_tet,
                SurfaceExtractionLimits {
                    max_face_bytes: exact_bytes,
                },
            )
            .unwrap(),
            boundary_triangles(&tet)
        );
        assert!(matches!(
            boundary_triangles_with_limits(
                validated_tet,
                SurfaceExtractionLimits {
                    max_face_bytes: exact_bytes - 1,
                },
            ),
            Err(MeshError::ResourceLimit {
                resource: "surface face workspace bytes",
                requested,
                limit,
            }) if requested == exact_bytes && limit == exact_bytes - 1
        ));

        let grid = DataSet::structured_grid("grid", [3, 3, 3], [0.0; 3], [1.0; 3]).unwrap();
        assert_eq!(
            boundary_triangles_with_limits(
                grid.validated().unwrap(),
                SurfaceExtractionLimits { max_face_bytes: 0 },
            )
            .unwrap(),
            boundary_triangles(&grid)
        );
    }
}
