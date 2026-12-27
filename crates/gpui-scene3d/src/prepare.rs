//! Chunked GPU-ready buffer preparation for large datasets.

// Rust guideline compliant 2026-02-21

use crate::SceneError;
use crate::scene::Actor;
use gpui_mesh::Association;

/// Default triangle budget per GPU chunk (about 12 MB of indices).
pub const DEFAULT_MAX_TRIANGLES: usize = 1_000_000;

/// One GPU-ready chunk: rebased `f32` positions, normals, scalars, indices.
///
/// Positions are rebased on the dataset centre before the `f64` to `f32`
/// conversion, so large world coordinates keep sub-millimetre precision in
/// the chunk while the host translates the chunk by `origin` in the model
/// matrix. Indices are chunk-local `u32`.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuChunk {
    /// World-space axis-aligned bounding box of this chunk's vertices.
    pub bounds: Option<gpui_mesh::Bounds>,
    /// Centre the positions were rebased on, in dataset coordinates.
    pub origin: [f64; 3],
    /// Rebased positions, three per vertex.
    pub positions: Vec<f32>,
    /// Smooth vertex normals, three per vertex.
    pub normals: Vec<f32>,
    /// Scalar coordinate per vertex, aligned with `positions` (zeros when uncolored).
    /// Raw values unless [`Self::scalar_domain`] is set; NaN marks missing data.
    pub scalars: Vec<f32>,
    /// Original linear domain when scalars encode unclamped domain coordinates.
    /// `None` denotes raw values, or zeros for a flat material.
    /// Use `[0, 1]` for the shader scalar range when this domain is present.
    pub scalar_domain: Option<[f64; 2]>,
    /// Chunk-local triangle indices.
    pub indices: Vec<u32>,
    /// Canonical unique wireframe edge pairs derived from `indices`, when requested.
    pub edges: Vec<u32>,
    /// Optional packed `[re, im]` phasor pairs (`2` floats per vertex).
    pub phasors: Vec<f32>,
    /// Optional real harmonic displacement vectors (`3` floats per vertex).
    pub disp_re: Vec<f32>,
    /// Optional imaginary harmonic displacement vectors (`3` floats per vertex).
    pub disp_im: Vec<f32>,
}

impl GpuChunk {
    /// Total GPU byte size of the chunk buffers.
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        ((self.positions.len()
            + self.normals.len()
            + self.scalars.len()
            + self.phasors.len()
            + self.disp_re.len()
            + self.disp_im.len())
            * 4
            + (self.indices.len() + self.edges.len()) * 4) as u64
    }

    /// Vertex count in the chunk.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }

    /// Triangle count in the chunk.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Face-normal sums accumulated across emitted surface chunks.
///
/// Single-chunk surfaces (the common case below the chunk triangle cap) store
/// sums directly per chunk-local vertex (`point_ids.len() * 12` bytes),
/// avoiding a full `dataset.point_count() * 12` allocation over interior
/// volume points. Only when a second chunk is emitted does accumulation
/// escalate to boundary-indexed global storage so vertices shared across
/// chunk boundaries shade continuously without allocating interior points.
enum NormalAccumulator {
    Empty,
    SingleChunk {
        sums: Vec<[f32; 3]>,
    },
    MultiChunk {
        point_to_slot: std::collections::HashMap<u32, usize>,
        sums: Vec<[f32; 3]>,
    },
}

impl NormalAccumulator {
    const fn new() -> Self {
        Self::Empty
    }

    fn accumulate(
        &mut self,
        first_chunk_point_ids: Option<&[u32]>,
        point_ids: &[u32],
        positions: &[f32],
        triangles: impl Iterator<Item = [u32; 3]>,
    ) {
        match self {
            Self::Empty => {
                let mut sums = vec![[0.0f32; 3]; point_ids.len()];
                accumulate_triangles(&mut sums, positions, triangles, |local| local);
                *self = Self::SingleChunk { sums };
            }
            Self::SingleChunk { .. } => {
                let Self::SingleChunk { mut sums } = std::mem::replace(self, Self::Empty) else {
                    unreachable!("matched SingleChunk");
                };
                let first_ids = first_chunk_point_ids.expect("first chunk point_ids retained");
                let mut point_to_slot = std::collections::HashMap::<u32, usize>::with_capacity(
                    first_ids.len() + point_ids.len(),
                );
                for (slot, &pid) in first_ids.iter().enumerate() {
                    if let Some(&existing) = point_to_slot.get(&pid) {
                        let dup = sums[slot];
                        sums[existing][0] += dup[0];
                        sums[existing][1] += dup[1];
                        sums[existing][2] += dup[2];
                    } else {
                        point_to_slot.insert(pid, slot);
                    }
                }
                let local_to_slot = map_chunk_slots(&mut point_to_slot, &mut sums, point_ids);
                accumulate_triangles(&mut sums, positions, triangles, |local| {
                    local_to_slot[local]
                });
                *self = Self::MultiChunk {
                    point_to_slot,
                    sums,
                };
            }
            Self::MultiChunk {
                point_to_slot,
                sums,
            } => {
                let local_to_slot = map_chunk_slots(point_to_slot, sums, point_ids);
                accumulate_triangles(sums, positions, triangles, |local| local_to_slot[local]);
            }
        }
    }

    #[inline]
    fn sum_at(&self, local: usize, point: u32) -> [f32; 3] {
        match self {
            Self::Empty => [0.0; 3],
            Self::SingleChunk { sums } => sums[local],
            Self::MultiChunk {
                point_to_slot,
                sums,
            } => point_to_slot
                .get(&point)
                .map_or([0.0; 3], |&slot| sums[slot]),
        }
    }

    /// Normalized normal for `(local, point)`, when the accumulated sum is
    /// cleanly normalizable. Degenerate or extreme-scale sums return
    /// `None` so callers keep the per-chunk result (which already went
    /// through the f64 reference fallback).
    fn finished_at(&self, local: usize, point: u32) -> Option<[f32; 3]> {
        let sum = self.sum_at(local, point);
        let squared = sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2];
        if !squared.is_normal() {
            return None;
        }
        let len = squared.sqrt();
        Some([sum[0] / len, sum[1] / len, sum[2] / len])
    }

    #[cfg(test)]
    fn allocated_slots(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::SingleChunk { sums } | Self::MultiChunk { sums, .. } => sums.len(),
        }
    }
}

fn map_chunk_slots(
    point_to_slot: &mut std::collections::HashMap<u32, usize>,
    sums: &mut Vec<[f32; 3]>,
    point_ids: &[u32],
) -> Vec<usize> {
    let mut local_to_slot = Vec::with_capacity(point_ids.len());
    for &pid in point_ids {
        let slot = *point_to_slot.entry(pid).or_insert_with(|| {
            let slot = sums.len();
            sums.push([0.0; 3]);
            slot
        });
        local_to_slot.push(slot);
    }
    local_to_slot
}

#[inline]
fn accumulate_triangles(
    sums: &mut [[f32; 3]],
    positions: &[f32],
    triangles: impl Iterator<Item = [u32; 3]>,
    slot_of: impl Fn(usize) -> usize,
) {
    for tri in triangles {
        let [ia, ib, ic] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let a = [
            positions[ia * 3],
            positions[ia * 3 + 1],
            positions[ia * 3 + 2],
        ];
        let b = [
            positions[ib * 3],
            positions[ib * 3 + 1],
            positions[ib * 3 + 2],
        ];
        let c = [
            positions[ic * 3],
            positions[ic * 3 + 1],
            positions[ic * 3 + 2],
        ];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        for local in [ia, ib, ic] {
            let sum = &mut sums[slot_of(local)];
            sum[0] += n[0];
            sum[1] += n[1];
            sum[2] += n[2];
        }
    }
}

/// Replace chunk-local normals with global ones wherever the global sum
/// finished cleanly, keeping the local (reference-fallback) result
/// otherwise.
fn scatter_global_normals(global: &NormalAccumulator, point_ids: &[u32], normals: &mut [f32]) {
    for (local, &point) in point_ids.iter().enumerate() {
        if let Some(n) = global.finished_at(local, point) {
            normals[local * 3..local * 3 + 3].copy_from_slice(&n);
        }
    }
}

fn chunk_world_bounds(
    dataset: &gpui_mesh::DataSet,
    point_ids: &[u32],
) -> Option<gpui_mesh::Bounds> {
    if point_ids.is_empty() {
        return None;
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for &point in point_ids {
        let p = dataset.positions[point as usize];
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    Some(gpui_mesh::Bounds { min, max })
}

/// Rebased positions, packed scalars, validity-filtered indices, and world AABB
/// for one point-scalar chunk.
type PointChunkParts = (Vec<f32>, Vec<f32>, Vec<u32>, Option<gpui_mesh::Bounds>);

fn point_chunk_parts(
    dataset: &gpui_mesh::DataSet,
    origin: [f64; 3],
    point_ids: &[u32],
    mut indices: Vec<u32>,
    point_scalars: Option<&[f64]>,
    valid: Option<&[bool]>,
    transport: crate::scalar::ScalarTransport,
) -> Result<PointChunkParts, SceneError> {
    let vertex_count = point_ids.len();
    let mut positions = Vec::with_capacity(vertex_count * 3);
    let mut scalars = vec![0.0f32; vertex_count];
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for (local, &point) in point_ids.iter().enumerate() {
        let p = dataset.positions[point as usize];
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
        positions.push((p[0] - origin[0]) as f32);
        positions.push((p[1] - origin[1]) as f32);
        positions.push((p[2] - origin[2]) as f32);
        if let Some(values) = point_scalars {
            let invalid = valid.is_some_and(|mask| !mask[point as usize]);
            let value = values[point as usize];
            scalars[local] = if invalid || !value.is_finite() {
                f32::NAN
            } else {
                transport.pack(value)?
            };
        }
    }
    // Reject triangles touching missing samples before either backend.
    // GPU correctness must not depend on NaN interpolation/fast-math rules.
    if scalars.iter().any(|value| !value.is_finite()) {
        let mut write = 0;
        for read in (0..indices.len()).step_by(3) {
            if indices[read..read + 3]
                .iter()
                .all(|&index| scalars[index as usize].is_finite())
            {
                indices.copy_within(read..read + 3, write);
                write += 3;
            }
        }
        indices.truncate(write);
    }
    let chunk_bounds = (!indices.is_empty() && vertex_count > 0)
        .then_some(gpui_mesh::Bounds { min, max });
    Ok((positions, scalars, indices, chunk_bounds))
}

/// Prepares every visible surface chunk of an actor for GPU upload.
///
/// The boundary surface is extracted once per chunk budget, positions are
/// rebased and converted, smooth normals are accumulated, and scalars are
/// gathered per vertex. Cell values remain constant on their owner's triangles;
/// vertices split only where converted scalar values disagree. Smooth geometric
/// normals are preserved across those splits. Point scalars are gathered per vertex.
/// Normal accumulation retries from source f64 edges when f32 arithmetic loses
/// range; this temporary workspace adds eight bytes per position component.
/// Positions and scalars still use f32 buffers; conversion is not lossless.
/// Domains outside the raw f32 profile use unclamped linear scalar coordinates;
/// map them with [`crate::PreparedTransfer::map_linear_position`]. The chunk
/// records that source domain in [`GpuChunk::scalar_domain`].
///
/// # Errors
///
/// Uses the default face-workspace limit from [`gpui_mesh::SurfaceExtractionLimits`].
/// Returns a mesh error for invalid geometry, field storage or workspace limits, or
/// [`SceneError::FieldNotFound`] for a missing or nonscalar coloring field.
/// Returns allocation errors for reference-normal storage or unsupported precision
/// when positions used by the reference calculation exceed the f32 buffer range.
/// Invalid transfer settings and unrepresentable finite scalar coordinates return
/// explicit errors; they are not converted to missing samples.
pub fn prepare_chunks(actor: &Actor, max_triangles: usize) -> Result<Vec<GpuChunk>, SceneError> {
    prepare_chunks_with_bounds(actor, max_triangles).map(|(_, chunks, _)| chunks)
}

pub(crate) fn prepare_chunks_with_bounds(
    actor: &Actor,
    max_triangles: usize,
) -> Result<PreparedChunks, SceneError> {
    prepare_chunks_with_bounds_and_limits(
        actor,
        max_triangles,
        gpui_mesh::SurfaceExtractionLimits::default(),
    )
}

/// Prepares actor chunks within an explicit temporary face-workspace limit.
///
/// The limit excludes source data, chunk/output arrays and GPU residency. See
/// [`gpui_mesh::SurfaceExtractionLimits`] for its exact scope. Other semantics
/// match [`prepare_chunks`].
///
/// # Errors
///
/// Returns geometry/field errors, face workspace/allocation errors or a missing
/// coloring field. A zero triangle budget is treated as one.
pub fn prepare_chunks_with_limits(
    actor: &Actor,
    max_triangles: usize,
    limits: gpui_mesh::SurfaceExtractionLimits,
) -> Result<Vec<GpuChunk>, SceneError> {
    prepare_chunks_with_bounds_and_limits(actor, max_triangles, limits).map(|(_, chunks, _)| chunks)
}

/// Prepared chunks plus each chunk's global point ids (retained for
/// scalar-only updates: packed scalars can be rebuilt from ids without
/// re-running surface extraction).
pub(crate) type PreparedChunks = (
    Option<gpui_mesh::Bounds>,
    Vec<GpuChunk>,
    Vec<std::sync::Arc<[u32]>>,
);

pub(crate) fn prepare_chunks_with_bounds_and_limits(
    actor: &Actor,
    max_triangles: usize,
    limits: gpui_mesh::SurfaceExtractionLimits,
) -> Result<PreparedChunks, SceneError> {
    let has_curvilinear = actor.dataset.cells.types.iter().any(|kind| {
        matches!(
            kind,
            gpui_mesh::CellType::Tri6 | gpui_mesh::CellType::Quad8 | gpui_mesh::CellType::Quad9
        )
    });
    let subdivided = if has_curvilinear {
        Some(gpui_mesh::subdivide_curvilinear_surface(
            &actor.dataset,
            actor.curvilinear_subdivisions.max(1),
        )?)
    } else {
        None
    };
    let active_dataset = subdivided.as_ref().unwrap_or(&actor.dataset);
    let checked = active_dataset.validated()?;
    let dataset = checked.as_dataset();
    let bounds = dataset.bounds();
    let origin = bounds.map_or([0.0; 3], |b| b.center());
    let scalar_lookup: Option<(Association, &[f64])> = if let Some((assoc, name)) = &actor.field {
        let field = dataset
            .field(*assoc, name)
            .and_then(gpui_mesh::Field::as_scalar)
            .ok_or_else(|| SceneError::FieldNotFound(name.clone()))?;
        Some((*assoc, field))
    } else {
        None
    };
    if dataset.cells.types.iter().all(|kind| kind.dimension() < 2) {
        return Ok((bounds, Vec::new(), Vec::new()));
    }
    let transport = crate::scalar::ScalarTransport::of(actor)?;
    let valid = actor
        .field
        .as_ref()
        .and_then(|(association, name)| dataset.field(*association, name))
        .and_then(|field| field.valid.as_deref());
    let max_triangles = max_triangles.clamp(1, DEFAULT_MAX_TRIANGLES);
    let mut global = NormalAccumulator::new();
    let mut out = Vec::new();
    let mut out_point_ids: Vec<std::sync::Arc<[u32]>> = Vec::new();

    if let Some((Association::Cell, values)) = scalar_lookup {
        // Single-pass cell-scalar extraction: accumulate normals while building
        // discontinuity-split chunks and tracking pre-split local vertex provenance.
        let mut split_provenance: Vec<Vec<u32>> = Vec::new();
        let mut seen = actor.wireframe.then(std::collections::HashSet::new);
        gpui_mesh::try_for_each_surface_chunk_with_limits(
            checked,
            max_triangles,
            limits,
            |chunk, owners| {
                let first_ids = out_point_ids.first().map(std::sync::Arc::as_ref);
                if let Some((gpu_chunk, point_ids, split_orig)) = cell_chunk(
                    dataset,
                    origin,
                    chunk,
                    owners,
                    CellScalars {
                        values,
                        valid,
                        transport,
                    },
                    &mut global,
                    first_ids,
                    seen.as_mut(),
                )? {
                    out.push(gpu_chunk);
                    out_point_ids.push(point_ids.into());
                    split_provenance.push(split_orig);
                }
                Ok::<(), SceneError>(())
            },
        )?;
        for ((chunk, point_ids), split_orig) in out
            .iter_mut()
            .zip(&out_point_ids)
            .zip(&split_provenance)
        {
            chunk.normals = finalize_chunk_normals(
                dataset,
                &global,
                point_ids,
                &chunk.positions,
                &chunk.indices,
                split_orig,
            )?;
            let (phasors, disp_re, disp_im) =
                extract_phasor_attributes(actor, dataset, point_ids, split_orig)?;
            chunk.phasors = phasors;
            chunk.disp_re = disp_re;
            chunk.disp_im = disp_im;
        }
        return Ok((bounds, out, out_point_ids));
    }

    let point_scalars = scalar_lookup.map(|(_, values)| values);
    // Single-pass point-scalar / uncolored extraction: extract chunks ONCE while
    // accumulating normals, then finalize normals in one linear pass.
    let mut seen_edges = actor.wireframe.then(std::collections::HashSet::new);
    gpui_mesh::try_for_each_surface_chunk_with_limits(
        checked,
        max_triangles,
        limits,
        |chunk, _owners| {
            let (positions, scalars, indices, chunk_bounds) = point_chunk_parts(
                dataset,
                origin,
                &chunk.point_ids,
                chunk.indices,
                point_scalars,
                valid,
                transport,
            )?;
            let first_ids = out_point_ids.first().map(std::sync::Arc::as_ref);
            global.accumulate(
                first_ids,
                &chunk.point_ids,
                &positions,
                indices.as_chunks::<3>().0.iter().copied(),
            );
            let edges = if actor.wireframe {
                wireframe_edges(&indices, &chunk.point_ids, seen_edges.as_mut())
            } else {
                Vec::new()
            };
            out.push(GpuChunk {
                bounds: chunk_bounds,
                origin,
                positions,
                normals: Vec::new(),
                scalars,
                scalar_domain: transport.domain(),
                indices,
                edges,
                phasors: Vec::new(),
                disp_re: Vec::new(),
                disp_im: Vec::new(),
            });
            out_point_ids.push(chunk.point_ids.into());
            Ok::<(), SceneError>(())
        },
    )?;
    for (chunk, point_ids) in out.iter_mut().zip(&out_point_ids) {
        chunk.normals = finalize_chunk_normals(
            dataset,
            &global,
            point_ids,
            &chunk.positions,
            &chunk.indices,
            &[],
        )?;
        let (phasors, disp_re, disp_im) =
            extract_phasor_attributes(actor, dataset, point_ids, &[])?;
        chunk.phasors = phasors;
        chunk.disp_re = disp_re;
        chunk.disp_im = disp_im;
    }
    Ok((bounds, out, out_point_ids))
}

type HarmonicAttributeBuffers = (Vec<f32>, Vec<f32>, Vec<f32>);

fn extract_phasor_attributes(
    actor: &Actor,
    dataset: &gpui_mesh::DataSet,
    orig_point_ids: &[u32],
    split_orig: &[u32],
) -> Result<HarmonicAttributeBuffers, SceneError> {
    let Some(phasor_name) = &actor.phasor_field else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    let phasor_vals = dataset
        .field(Association::Point, phasor_name)
        .and_then(|f| match &f.data {
            gpui_mesh::FieldData::Complex(c) => Some(c.as_ref()),
            _ => None,
        })
        .ok_or_else(|| SceneError::FieldNotFound(phasor_name.clone()))?;
    let disp_pair = if let Some((re_name, im_name)) = &actor.harmonic_displacement_fields {
        let re = dataset
            .field(Association::Point, re_name)
            .and_then(|f| match &f.data {
                gpui_mesh::FieldData::Vector(v) => Some(v.as_ref()),
                _ => None,
            })
            .ok_or_else(|| SceneError::FieldNotFound(re_name.clone()))?;
        let im = dataset
            .field(Association::Point, im_name)
            .and_then(|f| match &f.data {
                gpui_mesh::FieldData::Vector(v) => Some(v.as_ref()),
                _ => None,
            })
            .ok_or_else(|| SceneError::FieldNotFound(im_name.clone()))?;
        Some((re, im))
    } else {
        None
    };

    let total = orig_point_ids.len() + split_orig.len();
    let mut phasors = Vec::with_capacity(total * 2);
    let mut disp_re = Vec::with_capacity(total * 3);
    let mut disp_im = Vec::with_capacity(total * 3);
    let push_point = |point: usize,
                      phasors: &mut Vec<f32>,
                      disp_re: &mut Vec<f32>,
                      disp_im: &mut Vec<f32>| {
        let c = phasor_vals[point];
        phasors.push(c[0] as f32);
        phasors.push(c[1] as f32);
        if let Some((re, im)) = disp_pair {
            let r = re[point];
            let m = im[point];
            disp_re.extend_from_slice(&[r[0] as f32, r[1] as f32, r[2] as f32]);
            disp_im.extend_from_slice(&[m[0] as f32, m[1] as f32, m[2] as f32]);
        } else {
            disp_re.extend_from_slice(&[0.0; 3]);
            disp_im.extend_from_slice(&[0.0; 3]);
        }
    };
    for &p in orig_point_ids {
        push_point(p as usize, &mut phasors, &mut disp_re, &mut disp_im);
    }
    for &local in split_orig {
        let p = orig_point_ids[local as usize] as usize;
        push_point(p, &mut phasors, &mut disp_re, &mut disp_im);
    }
    Ok((phasors, disp_re, disp_im))
}

/// Finalizes per-vertex normals for a chunk from `NormalAccumulator` directly in one linear pass,
/// invoking the `f64` `reference_normals` fallback only when `f32` accumulation overflowed or
/// lost a non-degenerate tiny face.
fn finalize_chunk_normals(
    dataset: &gpui_mesh::DataSet,
    global: &NormalAccumulator,
    orig_point_ids: &[u32],
    positions: &[f32],
    indices: &[u32],
    split_orig: &[u32],
) -> Result<Vec<f32>, SceneError> {
    let orig_len = orig_point_ids.len();
    let total_vertices = positions.len() / 3;
    if indices.is_empty() {
        return Ok(vec![0.0f32; positions.len()]);
    }
    if positions[..orig_len * 3].iter().any(|v| !v.is_finite()) {
        return Err(SceneError::UnsupportedPrecision(
            "surface positions exceed the f32 geometry range",
        ));
    }
    let map_orig = |v: u32| -> u32 {
        let idx = v as usize;
        if idx < orig_len {
            v
        } else {
            split_orig[idx - orig_len]
        }
    };
    let mut needs_reference = false;
    let mut has_zero = false;
    for (local, &point) in orig_point_ids.iter().enumerate() {
        let sum = global.sum_at(local, point);
        if sum == [0.0; 3] {
            has_zero = true;
        } else {
            let sq = sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2];
            if !sq.is_normal() {
                needs_reference = true;
                break;
            }
        }
    }
    let lost_face = !needs_reference
        && has_zero
        && indices.as_chunks::<3>().0.iter().any(|&tri| {
            let orig_tri = tri.map(map_orig);
            orig_tri
                .iter()
                .any(|&i| global.sum_at(i as usize, orig_point_ids[i as usize]) == [0.0; 3])
                && face_normal_f64(dataset, orig_point_ids, orig_tri) != [0.0; 3]
        });

    if needs_reference || lost_face {
        let mut orig_normals = vec![0.0f32; orig_len * 3];
        orig_normals = reference_normals(
            dataset,
            orig_point_ids,
            &positions[..orig_len * 3],
            indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&tri| tri.map(map_orig)),
            orig_normals,
        )?;
        scatter_global_normals(global, orig_point_ids, &mut orig_normals);
        if split_orig.is_empty() {
            return Ok(orig_normals);
        }
        let mut normals = Vec::with_capacity(total_vertices * 3);
        normals.extend_from_slice(&orig_normals);
        for &src in split_orig {
            let s = src as usize * 3;
            normals.extend_from_slice(&orig_normals[s..s + 3]);
        }
        return Ok(normals);
    }

    let mut normals = vec![0.0f32; total_vertices * 3];
    for (local, &point) in orig_point_ids.iter().enumerate() {
        if let Some(n) = global.finished_at(local, point) {
            normals[local * 3..local * 3 + 3].copy_from_slice(&n);
        }
    }
    for (k, &src) in split_orig.iter().enumerate() {
        let s = src as usize * 3;
        let d = (orig_len + k) * 3;
        normals.copy_within(s..s + 3, d);
    }
    Ok(normals)
}

struct CellScalars<'a> {
    values: &'a [f64],
    valid: Option<&'a [bool]>,
    transport: crate::scalar::ScalarTransport,
}

type CellChunkParts = (GpuChunk, Vec<u32>, Vec<u32>);

#[allow(
    clippy::too_many_arguments,
    reason = "internal cell-chunk assembly helper"
)]
fn cell_chunk(
    dataset: &gpui_mesh::DataSet,
    origin: [f64; 3],
    mut chunk: gpui_mesh::SurfaceChunk,
    owners: &[usize],
    scalar_input: CellScalars<'_>,
    global: &mut NormalAccumulator,
    first_chunk_point_ids: Option<&[u32]>,
    seen_edges: Option<&mut std::collections::HashSet<u64>>,
) -> Result<Option<CellChunkParts>, SceneError> {
    let CellScalars {
        values,
        valid,
        transport,
    } = scalar_input;
    let valid_cell = |cell: usize| valid.is_none_or(|mask| mask[cell]) && values[cell].is_finite();
    if !owners.iter().any(|&cell| valid_cell(cell)) {
        return Ok(None);
    }
    let orig_point_len = chunk.point_ids.len();
    let chunk_bounds = chunk_world_bounds(dataset, &chunk.point_ids);
    let mut scalars = vec![f32::NAN; chunk.point_ids.len()];
    for (tri, &cell) in chunk.indices.as_chunks::<3>().0.iter().zip(owners) {
        if valid_cell(cell) {
            let packed = transport.pack(values[cell])?;
            for &point in tri {
                let scalar = &mut scalars[point as usize];
                if scalar.is_nan() {
                    *scalar = packed;
                }
            }
        }
    }
    let mut positions = Vec::with_capacity(chunk.point_ids.len() * 3);
    for &point in &chunk.point_ids {
        let p = dataset.positions[point as usize];
        positions.extend((0..3).map(|axis| (p[axis] - origin[axis]) as f32));
    }
    global.accumulate(
        first_chunk_point_ids,
        &chunk.point_ids,
        &positions,
        chunk
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(owners)
            .filter(|(_, cell)| valid_cell(**cell))
            .map(|(tri, _)| *tri),
    );
    // Reuse the ordinary vertices for their first scalar. Only discontinuities
    // need a map entry, appended position/scalar storage, and pre-split local provenance.
    let mut splits = std::collections::HashMap::<(u32, u32), u32>::new();
    let mut split_orig: Vec<u32> = Vec::new();
    let wireframe = seen_edges.is_some();
    let mut write = 0;
    for (read, &cell) in owners.iter().enumerate() {
        if !valid_cell(cell) {
            continue;
        }
        let scalar = transport.pack(values[cell])?;
        let tri = [
            chunk.indices[read * 3],
            chunk.indices[read * 3 + 1],
            chunk.indices[read * 3 + 2],
        ];
        for point in tri {
            let local = point as usize;
            let id = if scalars[local].to_bits() == scalar.to_bits() {
                point
            } else {
                *splits.entry((point, scalar.to_bits())).or_insert_with(|| {
                    let id = u32::try_from(scalars.len()).expect("chunk vertex bound");
                    positions.extend_from_within(local * 3..local * 3 + 3);
                    scalars.push(scalar);
                    split_orig.push(point);
                    if wireframe {
                        chunk.point_ids.push(chunk.point_ids[local]);
                    }
                    id
                })
            };
            chunk.indices[write] = id;
            write += 1;
        }
    }
    chunk.indices.truncate(write);
    chunk.indices.shrink_to_fit();
    positions.shrink_to_fit();
    scalars.shrink_to_fit();
    let edges = if wireframe {
        let edges = wireframe_edges(&chunk.indices, &chunk.point_ids, seen_edges);
        chunk.point_ids.truncate(orig_point_len);
        edges
    } else {
        Vec::new()
    };
    Ok(Some((
        GpuChunk {
            bounds: chunk_bounds,
            origin,
            positions,
            normals: Vec::new(),
            scalars,
            scalar_domain: transport.domain(),
            indices: chunk.indices,
            edges,
            phasors: Vec::new(),
            disp_re: Vec::new(),
            disp_im: Vec::new(),
        },
        chunk.point_ids,
        split_orig,
    )))
}

fn face_normal_f64(dataset: &gpui_mesh::DataSet, point_ids: &[u32], tri: [u32; 3]) -> [f64; 3] {
    let [a, b, c] = tri.map(|i| dataset.positions[point_ids[i as usize] as usize]);
    let ab: [f64; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
    let ac: [f64; 3] = std::array::from_fn(|axis| c[axis] - a[axis]);
    [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ]
}

fn reference_normals(
    dataset: &gpui_mesh::DataSet,
    point_ids: &[u32],
    positions: &[f32],
    triangles: impl Iterator<Item = [u32; 3]>,
    mut normals: Vec<f32>,
) -> Result<Vec<f32>, SceneError> {
    // Use source edges: subtracting the chunk origin and converting to f32 can
    // collapse a tiny face next to a large one. Representable rebased positions
    // bound source edge products well inside f64 range. Only unusual scales
    // allocate this workspace; ordinary output arithmetic stays unchanged.
    if positions.iter().any(|value| !value.is_finite()) {
        return Err(SceneError::UnsupportedPrecision(
            "surface positions exceed the f32 geometry range",
        ));
    }
    let mut sums = crate::limits::frame_buffer(positions.len(), 0.0f64)?;
    for tri in triangles {
        let n = face_normal_f64(dataset, point_ids, tri);
        for i in tri {
            for axis in 0..3 {
                sums[i as usize * 3 + axis] += n[axis];
            }
        }
    }
    for (sum, normal) in sums
        .as_chunks::<3>()
        .0
        .iter()
        .zip(normals.as_chunks_mut::<3>().0)
    {
        let squared = sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2];
        *normal = if squared.is_normal() {
            let length = squared.sqrt();
            sum.map(|v| (v / length) as f32)
        } else {
            // Source edges may be smaller than the converted positions. Keep
            // their nonzero area direction when squaring it would underflow.
            // The source cross products themselves still have finite precision.
            let scale = sum.iter().map(|v| v.abs()).fold(0.0, f64::max);
            if scale == 0.0 {
                [0.0; 3]
            } else {
                let scaled = sum.map(|v| v / scale);
                let length =
                    (scaled[0] * scaled[0] + scaled[1] * scaled[1] + scaled[2] * scaled[2]).sqrt();
                scaled.map(|v| (v / length) as f32)
            }
        };
    }
    Ok(normals)
}

fn wireframe_edges(
    indices: &[u32],
    point_ids: &[u32],
    seen: Option<&mut std::collections::HashSet<u64>>,
) -> Vec<u32> {
    let mut edges = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        for [a, b] in [[tri[0], tri[1]], [tri[1], tri[2]], [tri[2], tri[0]]] {
            if a != b {
                edges.push([a.min(b), a.max(b)]);
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    if let Some(seen) = seen {
        edges.retain(|edge| {
            let [a, b] = edge.map(|i| point_ids[i as usize]);
            seen.insert((u64::from(a.min(b)) << 32) | u64::from(a.max(b)))
        });
    }
    edges.shrink_to_fit();
    edges.into_flattened()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_mesh::{DataSet, Field};

    #[test]
    fn shared_vertices_keep_one_normal_across_chunk_boundaries() {
        // A folded strip: two triangle fans meeting at an angle along
        // the shared edge (points 1-2). With one triangle per chunk the
        // shared vertices appear in many chunks; their normals must
        // match the single-chunk reference everywhere.
        let dataset = DataSet::surface(
            "fold",
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
            ],
            &[[0, 1, 2], [0, 2, 3], [1, 4, 5], [1, 5, 2]],
        );
        let reference = prepare_chunks(&Actor::new(dataset.clone()), 100).unwrap();
        assert_eq!(reference.len(), 1);
        let reference = &reference[0];
        // Map reference normals by exact position.
        let normal_at = |chunk: &GpuChunk, position: &[f32; 3]| {
            let index = chunk
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .position(|p| p == position)
                .expect("position present");
            chunk.normals[index * 3..index * 3 + 3].to_vec()
        };
        for budget in [1, 2] {
            let chunks = prepare_chunks(&Actor::new(dataset.clone()), budget).unwrap();
            assert!(chunks.len() > 1, "budget {budget} must split chunks");
            for chunk in &chunks {
                for position in chunk.positions.as_chunks::<3>().0 {
                    assert_eq!(
                        normal_at(chunk, position),
                        normal_at(reference, position),
                        "budget {budget}: discontinuous normal at {position:?}"
                    );
                }
            }
        }
        // Cell-scalar path shares the global accumulation too.
        let cell_dataset = dataset
            .clone()
            .with_field(Field::scalar("p", vec![0.0, 0.0, 1.0, 1.0]).on_cells());
        let cell_actor = Actor::new(cell_dataset)
            .coloured_by_cell("p", crate::TransferFunction::viridis([0.0, 1.0]));
        for chunk in prepare_chunks(&cell_actor, 1).unwrap() {
            for position in chunk.positions.as_chunks::<3>().0 {
                assert_eq!(
                    normal_at(&chunk, position),
                    normal_at(reference, position),
                    "cell path: discontinuous normal at {position:?}"
                );
            }
        }
    }

    #[test]
    fn public_preparation_rejects_invalid_cell_field_storage_before_gathering() {
        let dataset = DataSet::structured_grid("cell", [2; 3], [0.0; 3], [1.0; 3]).unwrap();
        for field in [Field::scalar("p", vec![]).on_cells(), {
            let mut field = Field::scalar("p", vec![0.0]).on_cells();
            field.valid = Some(vec![true, true].into());
            field
        }] {
            let actor = Actor::new(dataset.clone().with_field(field))
                .coloured_by_cell("p", crate::TransferFunction::viridis([0.0, 1.0]));
            assert!(matches!(
                prepare_chunks(&actor, 10),
                Err(SceneError::Mesh(_))
            ));
        }
    }

    #[test]
    fn cell_colors_split_only_discontinuities_and_keep_geometric_normals() {
        let dataset =
            DataSet::structured_grid("pair", [3, 2, 2], [-1.0, -0.5, -0.5], [1.0; 3]).unwrap();
        let reference = prepare_chunks(&Actor::new(dataset.clone()), 100).unwrap();
        let original = &reference[0];
        for values in [vec![0.0, 0.0], vec![0.0, 1.0]] {
            let expected_vertices = if values[0] == values[1] { 12 } else { 16 };
            let actor = Actor::new(
                dataset
                    .clone()
                    .with_field(Field::scalar("p", values).on_cells()),
            )
            .coloured_by_cell("p", crate::TransferFunction::viridis([0.0, 1.0]))
            .wireframe(true);
            let chunks = prepare_chunks(&actor, 100).unwrap();
            assert_eq!(chunks.len(), 1);
            let chunk = &chunks[0];
            assert_eq!(chunk.vertex_count(), expected_vertices);
            for (i, position) in chunk.positions.as_chunks::<3>().0.iter().enumerate() {
                let source = original
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .position(|p| p == position)
                    .unwrap();
                assert_eq!(
                    &chunk.normals[i * 3..i * 3 + 3],
                    &original.normals[source * 3..source * 3 + 3]
                );
            }
            for tri in chunk.indices.as_chunks::<3>().0 {
                let values = tri.map(|i| chunk.scalars[i as usize]);
                assert!(
                    values.iter().all(|v| *v == values[0]),
                    "cell value interpolates across owners"
                );
            }
            let expected_edges = prepare_chunks(&Actor::new(dataset.clone()).wireframe(true), 100)
                .unwrap()[0]
                .edges
                .len();
            assert_eq!(
                chunk.edges.len(),
                expected_edges,
                "scalar seams duplicate wire edges"
            );
        }
    }

    #[test]
    fn cell_scalar_seams_keep_one_wire_edge_across_chunk_boundaries() {
        let dataset = DataSet::surface(
            "quad",
            vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            &[[0, 1, 2], [0, 2, 3]],
        );
        for budget in [1, 2, 100] {
            let actor = Actor::new(
                dataset
                    .clone()
                    .with_field(Field::scalar("p", vec![0.0, 1.0]).on_cells()),
            )
            .coloured_by_cell("p", crate::TransferFunction::viridis([0.0, 1.0]))
            .wireframe(true);
            let chunks = prepare_chunks(&actor, budget).unwrap();
            assert_eq!(chunks.iter().map(|c| c.edges.len() / 2).sum::<usize>(), 5);
            let mut actor = actor;
            actor.dataset.cell_data[0].valid = Some(vec![false, true].into());
            let chunks = prepare_chunks(&actor, budget).unwrap();
            assert_eq!(chunks.iter().map(|c| c.edges.len() / 2).sum::<usize>(), 3);
        }
    }

    #[test]
    fn wire_edges_are_unique_across_winding_and_chunk_boundaries() {
        let dataset = DataSet::surface(
            "quad",
            vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            &[[0, 1, 2], [0, 2, 3]],
        );
        for budget in [1, 2] {
            for reversed in [false, true] {
                let mut dataset = dataset.clone();
                if reversed {
                    dataset.cells = gpui_mesh::Cells::triangles(&[[2, 1, 0], [3, 2, 0]]);
                }
                let chunks = prepare_chunks(&Actor::new(dataset).wireframe(true), budget).unwrap();
                assert_eq!(chunks.iter().map(|c| c.edges.len() / 2).sum::<usize>(), 5);
                let mut pairs = std::collections::HashSet::new();
                for chunk in chunks {
                    for edge in chunk.edges.as_chunks::<2>().0 {
                        let p = edge.map(|i| {
                            [
                                chunk.positions[i as usize * 3].to_bits(),
                                chunk.positions[i as usize * 3 + 1].to_bits(),
                                chunk.positions[i as usize * 3 + 2].to_bits(),
                            ]
                        });
                        let key = if p[0] < p[1] {
                            (p[0], p[1])
                        } else {
                            (p[1], p[0])
                        };
                        assert!(pairs.insert(key), "duplicate shared edge");
                    }
                }
            }
        }
        let mut field = Field::scalar("p", vec![0.0; 4]);
        field.valid = Some(vec![true, true, true, false].into());
        let actor = Actor::new(dataset.with_field(field))
            .coloured_by("p", crate::TransferFunction::viridis([0.0, 1.0]))
            .wireframe(true);
        assert_eq!(
            prepare_chunks(&actor, 1)
                .unwrap()
                .iter()
                .map(|c| c.edges.len() / 2)
                .sum::<usize>(),
            3
        );
    }

    #[test]
    fn prepares_rebased_chunks_with_scalars() {
        let ds = DataSet::structured_grid("g", [3, 3, 3], [1000.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", vec![2.0; 27]));
        let actor = Actor::new(ds).coloured_by("p", crate::TransferFunction::viridis([0.0, 4.0]));
        let chunks = prepare_chunks(&actor, 10).unwrap();
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.triangle_count() <= 10));
        // Rebased positions stay near the chunk origin despite the 1000 offset.
        assert!(
            chunks[0].positions.iter().all(|v| v.abs() <= 2.0),
            "positions not rebased"
        );
        assert!(chunks[0].scalars.iter().all(|s| *s == 2.0));
        assert!(chunks[0].byte_len() > 0);
    }

    #[test]
    fn missing_field_is_an_error_not_a_panic() {
        let ds = DataSet::surface(
            "s",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        let actor =
            Actor::new(ds).coloured_by("nope", crate::TransferFunction::viridis([0.0, 1.0]));
        assert!(matches!(
            prepare_chunks(&actor, 100),
            Err(SceneError::FieldNotFound(_))
        ));
    }

    #[test]
    fn masked_point_and_cell_values_do_not_become_valid_colors() {
        for association in [Association::Point, Association::Cell] {
            let count = if association == Association::Point {
                3
            } else {
                1
            };
            let mut field = Field::scalar("p", vec![0.5; count]);
            field.association = association;
            field.valid = Some(vec![false; count].into());
            let dataset = DataSet::surface(
                "masked",
                vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                &[[0, 1, 2]],
            )
            .with_field(field);
            let mut actor = Actor::new(dataset);
            actor.field = Some((association, "p".into()));
            let chunks = prepare_chunks(&actor, 100).unwrap();
            assert!(
                chunks
                    .iter()
                    .flat_map(|c| &c.scalars)
                    .all(|value| value.is_nan())
            );
            assert!(chunks.iter().all(|chunk| chunk.indices.is_empty()));
        }
    }

    #[test]
    fn normal_accumulator_avoids_interior_points_on_single_and_multi_chunk_volumes() {
        // 10^3 = 1000 points, only 1000 - 8^3 = 488 boundary points.
        let volume = DataSet::structured_grid("vol", [10, 10, 10], [-1.0; 3], [0.2; 3]).unwrap();
        let checked = volume.validated().unwrap();
        let mut single = NormalAccumulator::new();
        let mut first_ids: Option<Vec<u32>> = None;
        gpui_mesh::try_for_each_surface_chunk_with_limits(
            checked,
            DEFAULT_MAX_TRIANGLES,
            gpui_mesh::SurfaceExtractionLimits::default(),
            |chunk, _| {
                let positions: Vec<f32> = chunk
                    .point_ids
                    .iter()
                    .flat_map(|&p| volume.positions[p as usize].map(|v| v as f32))
                    .collect();
                single.accumulate(
                    first_ids.as_deref(),
                    &chunk.point_ids,
                    &positions,
                    chunk.indices.as_chunks::<3>().0.iter().copied(),
                );
                if first_ids.is_none() {
                    first_ids = Some(chunk.point_ids);
                }
                Ok::<(), SceneError>(())
            },
        )
        .unwrap();
        assert!(matches!(single, NormalAccumulator::SingleChunk { .. }));
        assert_eq!(single.allocated_slots(), 488);
        assert!(single.allocated_slots() < volume.point_count());

        // Multi-chunk escalation only allocates boundary vertices, never interior points.
        let mut multi = NormalAccumulator::new();
        let mut first_ids: Option<Vec<u32>> = None;
        let mut chunk_count = 0usize;
        gpui_mesh::try_for_each_surface_chunk_with_limits(
            checked,
            64,
            gpui_mesh::SurfaceExtractionLimits::default(),
            |chunk, _| {
                chunk_count += 1;
                let positions: Vec<f32> = chunk
                    .point_ids
                    .iter()
                    .flat_map(|&p| volume.positions[p as usize].map(|v| v as f32))
                    .collect();
                multi.accumulate(
                    first_ids.as_deref(),
                    &chunk.point_ids,
                    &positions,
                    chunk.indices.as_chunks::<3>().0.iter().copied(),
                );
                if first_ids.is_none() {
                    first_ids = Some(chunk.point_ids);
                }
                Ok::<(), SceneError>(())
            },
        )
        .unwrap();
        assert!(chunk_count > 1);
        assert!(matches!(multi, NormalAccumulator::MultiChunk { .. }));
        assert_eq!(multi.allocated_slots(), 488);
    }

    #[test]
    fn curvilinear_tri6_actor_subdivides_during_scene_preparation() {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.25],
            [0.5, 0.5, 0.25],
            [0.0, 0.5, 0.25],
        ];
        let ds = DataSet::new(
            "curved_tri6",
            positions,
            gpui_mesh::Cells::from_cells(&[(gpui_mesh::CellType::Tri6, &[0, 1, 2, 3, 4, 5][..])]),
        )
        .with_field(Field::scalar("spl", vec![80.0, 82.0, 84.0, 81.0, 83.0, 82.0]));
        let actor = Actor::new(ds)
            .coloured_by("spl", crate::TransferFunction::viridis([75.0, 90.0]))
            .curvilinear_subdivisions(4);
        let chunks = prepare_chunks(&actor, 1000).unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].triangle_count(), 16);
        assert!(chunks[0].positions.iter().any(|v| *v > 0.05));
    }
}
