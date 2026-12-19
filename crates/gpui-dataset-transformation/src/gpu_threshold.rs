//! GPU threshold selection: classify → blocked exclusive scan → scatter.
//!
//! The portable-compute pipeline for cell selection (audit Phase C):
//! a classify kernel flags kept cells with exactly the CPU
//! [`threshold`](crate::threshold) semantics (invalid nodes never
//! match; `All` rejects any invalid node), a three-pass blocked scan
//! turns flags into output offsets, and a scatter kernel compacts the
//! kept cell indices. Dataset assembly reuses the CPU subset builder,
//! so GPU and CPU threshold outputs are identical by construction.
//!
//! Scalar comparison happens in `f32` (values and bounds are cast);
//! values that round across a bound in `f32` may classify differently
//! from the `f64` CPU path within one `f32` ULP of the bound.
//!
//! Cost profile (measured, M4 Pro, 48³ grid): one-shot GPU threshold
//! is ~2.6x slower than the CPU filter (4.4 ms vs 1.7 ms) because
//! connectivity upload and readback dominate. The pipeline pays off
//! for repeated selection over resident data and as the portable
//! classify/scan/compact substrate; one-shot callers should prefer
//! the CPU filter.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use crate::gpu::{GpuError, GpuFlow, checked_storage_bytes, dispatch_plan};
use crate::threshold::{ThresholdMode, subset_indices};
use gpui_mesh::{Association, DataSet};

const CLASSIFY_WGSL: &str = r"
struct Uniforms {
    cell_count: u32,
    grid_stride: u32,
    lower: f32,
    upper: f32,
    mode: u32,
    cell_association: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> values: array<f32>;
@group(0) @binding(2) var<storage, read> offsets: array<u32>;
@group(0) @binding(3) var<storage, read> connectivity: array<u32>;
@group(0) @binding(4) var<storage, read_write> flags: array<u32>;

fn in_range(value: f32) -> bool {
    return value >= uniforms.lower && value <= uniforms.upper;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let cell = id.x + id.y * uniforms.grid_stride;
    if (cell >= uniforms.cell_count) {
        return;
    }
    var keep = false;
    if (uniforms.cell_association == 1u) {
        keep = in_range(values[cell]);
    } else if (uniforms.mode == 0u) {
        keep = true;
        for (var i: u32 = offsets[cell]; i < offsets[cell + 1u]; i = i + 1u) {
            keep = keep && in_range(values[connectivity[i]]);
        }
    } else {
        for (var i: u32 = offsets[cell]; i < offsets[cell + 1u]; i = i + 1u) {
            keep = keep || in_range(values[connectivity[i]]);
        }
    }
    flags[cell] = select(0u, 1u, keep);
}
";

const SCAN_WGSL: &str = r"
struct Uniforms {
    count: u32,
    grid_stride: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> flags: array<u32>;
@group(0) @binding(2) var<storage, read_write> scanned: array<u32>;
@group(0) @binding(3) var<storage, read_write> block_sums: array<u32>;

var<workgroup> thread_sums: array<u32, 256>;

// Block-local exclusive scan: thread-serial chunks of 16, then a parallel
// 256-lane Hillis-Steele scan across the workgroup. Block totals go to block_sums.
@compute @workgroup_size(256)
fn main(
    @builtin(workgroup_id) workgroup_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
) {
    let block = workgroup_id.x + workgroup_id.y * uniforms.grid_stride;
    let block_count = (uniforms.count + 4095u) / 4096u;
    if (block >= block_count) {
        return;
    }
    let tid = local_id.x;
    let base = block * 4096u + tid * 16u;
    var sum = 0u;
    for (var k: u32 = 0u; k < 16u; k = k + 1u) {
        let i = base + k;
        if (i < uniforms.count) {
            scanned[i] = sum;
            sum = sum + flags[i];
        }
    }
    thread_sums[tid] = sum;
    workgroupBarrier();
    for (var offset: u32 = 1u; offset < 256u; offset = offset << 1u) {
        var addend = 0u;
        if (tid >= offset) {
            addend = thread_sums[tid - offset];
        }
        workgroupBarrier();
        thread_sums[tid] = thread_sums[tid] + addend;
        workgroupBarrier();
    }
    if (tid == 255u) {
        block_sums[block] = thread_sums[255u];
    }
    let excl = thread_sums[tid] - sum;
    for (var k: u32 = 0u; k < 16u; k = k + 1u) {
        let i = base + k;
        if (i < uniforms.count) {
            scanned[i] = scanned[i] + excl;
        }
    }
}
";

const SCAN_TOTALS_WGSL: &str = r"
struct Uniforms {
    block_count: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> block_sums: array<u32>;
@group(0) @binding(2) var<storage, read_write> block_offsets: array<u32>;
@group(0) @binding(3) var<storage, read_write> total: array<u32>;

var<workgroup> shared_vals: array<u32, 256>;
var<workgroup> carry: u32;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) local_id: vec3<u32>) {
    let tid = local_id.x;
    if (tid == 0u) {
        carry = 0u;
    }
    workgroupBarrier();
    let chunks = (uniforms.block_count + 255u) / 256u;
    for (var chunk: u32 = 0u; chunk < chunks; chunk = chunk + 1u) {
        let idx = chunk * 256u + tid;
        let val = select(0u, block_sums[idx], idx < uniforms.block_count);
        shared_vals[tid] = val;
        workgroupBarrier();

        for (var offset: u32 = 1u; offset < 256u; offset = offset << 1u) {
            var addend = 0u;
            if (tid >= offset) {
                addend = shared_vals[tid - offset];
            }
            workgroupBarrier();
            shared_vals[tid] = shared_vals[tid] + addend;
            workgroupBarrier();
        }

        let chunk_base = carry;
        if (idx < uniforms.block_count) {
            block_offsets[idx] = chunk_base + shared_vals[tid] - val;
        }
        workgroupBarrier();
        if (tid == 255u) {
            carry = chunk_base + shared_vals[255u];
        }
        workgroupBarrier();
    }
    if (tid == 0u) {
        total[0] = carry;
    }
}
";

const SCATTER_WGSL: &str = r"
struct Uniforms {
    count: u32,
    grid_stride: u32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var<storage, read> flags: array<u32>;
@group(0) @binding(2) var<storage, read> scanned: array<u32>;
@group(0) @binding(3) var<storage, read> block_offsets: array<u32>;
@group(0) @binding(4) var<storage, read_write> kept: array<u32>;

@compute @workgroup_size(256)
fn main(
    @builtin(workgroup_id) workgroup_id: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
) {
    let block = workgroup_id.x + workgroup_id.y * uniforms.grid_stride;
    let base = block * 4096u + local_id.x * 16u;
    for (var k: u32 = 0u; k < 16u; k = k + 1u) {
        let i = base + k;
        if (i < uniforms.count && flags[i] == 1u) {
            kept[scanned[i] + block_offsets[block]] = i;
        }
    }
}
";

fn uniform_binding(index: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: index,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_binding(index: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: index,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bind(index: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: index,
        resource: buffer.as_entire_binding(),
    }
}

/// Rounds `required` bytes up to the next power of two (minimum 256 bytes),
/// clamped to `max_limit` (which is already verified `>= required`).
fn next_power_of_two_capacity(required: u64, max_limit: u64) -> u64 {
    let required = required.max(4);
    let target = required
        .max(256)
        .checked_next_power_of_two()
        .unwrap_or(max_limit);
    target.min(max_limit).max(required)
}

#[derive(Debug)]
struct PooledBuffer {
    buffer: wgpu::Buffer,
    capacity: u64,
}

impl PooledBuffer {
    fn new(device: &wgpu::Device, label: &str, capacity: u64, usage: wgpu::BufferUsages) -> Self {
        let capacity = capacity.max(4);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage,
            mapped_at_creation: false,
        });
        Self { buffer, capacity }
    }

    /// Grows this buffer by power-of-two capacity when `required > self.capacity`.
    /// Returns `true` iff a new buffer was allocated.
    fn ensure(
        &mut self,
        device: &wgpu::Device,
        label: &str,
        required: u64,
        max_limit: u64,
        usage: wgpu::BufferUsages,
    ) -> bool {
        if self.capacity >= required {
            return false;
        }
        let capacity = next_power_of_two_capacity(required, max_limit);
        self.buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage,
            mapped_at_creation: false,
        });
        self.capacity = capacity;
        true
    }
}

/// Retained GPU buffer pool and cached bind groups for [`GpuFlow::threshold_cells`].
#[derive(Debug)]
struct ThresholdBufferPool {
    classify_uniforms: wgpu::Buffer,
    scan_uniforms: wgpu::Buffer,
    totals_uniforms: wgpu::Buffer,
    total_buffer: wgpu::Buffer,
    values: PooledBuffer,
    offsets: PooledBuffer,
    connectivity: PooledBuffer,
    flags: PooledBuffer,
    scanned: PooledBuffer,
    kept: PooledBuffer,
    block_sums: PooledBuffer,
    block_offsets: PooledBuffer,
    readback_staging: PooledBuffer,
    classify_group: wgpu::BindGroup,
    scan_group: wgpu::BindGroup,
    totals_group: wgpu::BindGroup,
    scatter_group: wgpu::BindGroup,
    #[cfg(test)]
    reallocations: u64,
    #[cfg(test)]
    connectivity_uploads: u64,
}

impl ThresholdBufferPool {
    fn make_classify_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        values: &wgpu::Buffer,
        offsets: &wgpu::Buffer,
        connectivity: &wgpu::Buffer,
        flags: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("threshold classify bind group"),
            layout,
            entries: &[
                bind(0, uniforms),
                bind(1, values),
                bind(2, offsets),
                bind(3, connectivity),
                bind(4, flags),
            ],
        })
    }

    fn make_scan_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        flags: &wgpu::Buffer,
        scanned: &wgpu::Buffer,
        block_sums: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("threshold scan bind group"),
            layout,
            entries: &[
                bind(0, uniforms),
                bind(1, flags),
                bind(2, scanned),
                bind(3, block_sums),
            ],
        })
    }

    fn make_totals_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        block_sums: &wgpu::Buffer,
        block_offsets: &wgpu::Buffer,
        total_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("threshold totals bind group"),
            layout,
            entries: &[
                bind(0, uniforms),
                bind(1, block_sums),
                bind(2, block_offsets),
                bind(3, total_buffer),
            ],
        })
    }

    fn make_scatter_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        flags: &wgpu::Buffer,
        scanned: &wgpu::Buffer,
        block_offsets: &wgpu::Buffer,
        kept: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("threshold scatter bind group"),
            layout,
            entries: &[
                bind(0, uniforms),
                bind(1, flags),
                bind(2, scanned),
                bind(3, block_offsets),
                bind(4, kept),
            ],
        })
    }

    fn new(
        device: &wgpu::Device,
        classify_layout: &wgpu::BindGroupLayout,
        scan_layout: &wgpu::BindGroupLayout,
        totals_layout: &wgpu::BindGroupLayout,
        scatter_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let uniform_usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let make_uniform = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 32,
                usage: uniform_usage,
                mapped_at_creation: false,
            })
        };
        let classify_uniforms = make_uniform("threshold classify uniforms");
        let scan_uniforms = make_uniform("threshold scan uniforms");
        let totals_uniforms = make_uniform("threshold totals uniforms");
        let total_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("threshold total"),
            size: 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let in_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let scratch_usage = wgpu::BufferUsages::STORAGE;
        let kept_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        let staging_usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;

        let values = PooledBuffer::new(device, "threshold values", 4, in_usage);
        let offsets = PooledBuffer::new(device, "threshold offsets", 4, in_usage);
        let connectivity = PooledBuffer::new(device, "threshold connectivity", 4, in_usage);
        let flags = PooledBuffer::new(device, "threshold flags", 4, scratch_usage);
        let scanned = PooledBuffer::new(device, "threshold scan", 4, scratch_usage);
        let kept = PooledBuffer::new(device, "threshold kept", 4, kept_usage);
        let block_sums = PooledBuffer::new(device, "threshold block sums", 4, scratch_usage);
        let block_offsets = PooledBuffer::new(device, "threshold block offsets", 4, scratch_usage);
        let readback_staging = PooledBuffer::new(device, "threshold readback", 8, staging_usage);

        let classify_group = Self::make_classify_group(
            device,
            classify_layout,
            &classify_uniforms,
            &values.buffer,
            &offsets.buffer,
            &connectivity.buffer,
            &flags.buffer,
        );
        let scan_group = Self::make_scan_group(
            device,
            scan_layout,
            &scan_uniforms,
            &flags.buffer,
            &scanned.buffer,
            &block_sums.buffer,
        );
        let totals_group = Self::make_totals_group(
            device,
            totals_layout,
            &totals_uniforms,
            &block_sums.buffer,
            &block_offsets.buffer,
            &total_buffer,
        );
        let scatter_group = Self::make_scatter_group(
            device,
            scatter_layout,
            &scan_uniforms,
            &flags.buffer,
            &scanned.buffer,
            &block_offsets.buffer,
            &kept.buffer,
        );

        Self {
            classify_uniforms,
            scan_uniforms,
            totals_uniforms,
            total_buffer,
            values,
            offsets,
            connectivity,
            flags,
            scanned,
            kept,
            block_sums,
            block_offsets,
            readback_staging,
            classify_group,
            scan_group,
            totals_group,
            scatter_group,
            #[cfg(test)]
            reallocations: 0,
            #[cfg(test)]
            connectivity_uploads: 0,
        }
    }

    #[cfg(test)]
    fn record_reallocations(&mut self, count: u64) {
        self.reallocations = self.reallocations.saturating_add(count);
    }

    #[cfg(test)]
    fn record_connectivity_upload(&mut self) {
        self.connectivity_uploads = self.connectivity_uploads.saturating_add(1);
    }
}

fn write_uniform_words(queue: &wgpu::Queue, buffer: &wgpu::Buffer, words: &[u32]) {
    let mut bytes = [0u8; 32];
    for (i, &word) in words.iter().enumerate() {
        bytes[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }
    queue.write_buffer(buffer, 0, &bytes[..words.len() * 4]);
}

/// Compiled threshold pipelines and retained buffer pool, built once per
/// [`GpuFlow`] instead of per call.
#[derive(Debug)]
pub(crate) struct ThresholdPipelines {
    classify_layout: wgpu::BindGroupLayout,
    classify: wgpu::ComputePipeline,
    scan_layout: wgpu::BindGroupLayout,
    scan: wgpu::ComputePipeline,
    totals_layout: wgpu::BindGroupLayout,
    totals: wgpu::ComputePipeline,
    scatter_layout: wgpu::BindGroupLayout,
    scatter: wgpu::ComputePipeline,
    pool: std::sync::Mutex<ThresholdBufferPool>,
}

impl ThresholdPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        fn make_pipeline(
            device: &wgpu::Device,
            label: &str,
            source: &str,
            entries: &[wgpu::BindGroupLayoutEntry],
        ) -> (wgpu::BindGroupLayout, wgpu::ComputePipeline) {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
            (layout, pipeline)
        }
        let (classify_layout, classify) = make_pipeline(
            device,
            "threshold classify",
            CLASSIFY_WGSL,
            &[
                uniform_binding(0),
                storage_binding(1, true),
                storage_binding(2, true),
                storage_binding(3, true),
                storage_binding(4, false),
            ],
        );
        let (scan_layout, scan) = make_pipeline(
            device,
            "threshold scan",
            SCAN_WGSL,
            &[
                uniform_binding(0),
                storage_binding(1, true),
                storage_binding(2, false),
                storage_binding(3, false),
            ],
        );
        let (totals_layout, totals) = make_pipeline(
            device,
            "threshold scan totals",
            SCAN_TOTALS_WGSL,
            &[
                uniform_binding(0),
                storage_binding(1, true),
                storage_binding(2, false),
                storage_binding(3, false),
            ],
        );
        let (scatter_layout, scatter) = make_pipeline(
            device,
            "threshold scatter",
            SCATTER_WGSL,
            &[
                uniform_binding(0),
                storage_binding(1, true),
                storage_binding(2, true),
                storage_binding(3, true),
                storage_binding(4, false),
            ],
        );
        let pool = ThresholdBufferPool::new(
            device,
            &classify_layout,
            &scan_layout,
            &totals_layout,
            &scatter_layout,
        );
        Self {
            classify_layout,
            classify,
            scan_layout,
            scan,
            totals_layout,
            totals,
            scatter_layout,
            scatter,
            pool: std::sync::Mutex::new(pool),
        }
    }

    #[cfg(test)]
    pub(crate) fn stats(&self) -> (u64, u64) {
        let pool = self
            .pool
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (pool.reallocations, pool.connectivity_uploads)
    }
}

impl GpuFlow {
    /// Classifies, scans, and compacts threshold-kept cell indices on
    /// the GPU, in source order.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid datasets/bounds, missing or
    /// non-scalar fields, device-limit overflows, or GPU readback
    /// failure.
    pub fn threshold_cells(
        &self,
        dataset: &DataSet,
        field_name: &str,
        association: Association,
        lower: f64,
        upper: f64,
        mode: ThresholdMode,
    ) -> Result<Vec<usize>, TransformError> {
        dataset.validate()?;
        if lower.is_nan() || upper.is_nan() || lower > upper {
            return Err(TransformError::Degenerate(
                "threshold bounds must be ordered and not NaN".into(),
            ));
        }
        let field = dataset
            .field(association, field_name)
            .ok_or_else(|| TransformError::FieldNotFound(field_name.into()))?;
        let values = field
            .as_scalar()
            .ok_or_else(|| TransformError::WrongFieldShape {
                field: field_name.into(),
                reason: "threshold requires a scalar field".into(),
            })?;
        let cell_count = dataset.cell_count();
        if cell_count == 0 {
            return Ok(Vec::new());
        }

        // Synchronous readback traps on the wasm main thread; fail before
        // allocating/uploading buffers on wasm.
        #[cfg(target_family = "wasm")]
        {
            let _ = (values, mode);
            return Err(TransformError::Degenerate(
                GpuError::Readback("blocking GPU readback unsupported on wasm".to_string())
                    .to_string(),
            ));
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let packed: Vec<f32> = values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    if field.is_valid(index) {
                        *value as f32
                    } else {
                        f32::NAN
                    }
                })
                .collect();
            let device = &**self.device();
            let queue = &**self.queue();
            let too_large = |e: GpuError| TransformError::Degenerate(e.to_string());
            let values_bytes =
                checked_storage_bytes(packed.len(), 4, device, "threshold values")
                    .map_err(too_large)?;
            let cell_bytes = checked_storage_bytes(cell_count, 4, device, "threshold flags")
                .map_err(too_large)?;
            let blocks = cell_count.div_ceil(4096);
            let block_bytes =
                checked_storage_bytes(blocks, 4, device, "threshold block sums")
                    .map_err(too_large)?;
            let limits = device.limits();
            let max_storage = limits
                .max_buffer_size
                .min(limits.max_storage_buffer_binding_size);
            let readback_bytes = cell_count
                .checked_add(1)
                .and_then(|words| words.checked_mul(4))
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or_else(|| {
                    TransformError::Degenerate("threshold readback: size overflow".into())
                })?;
            if readback_bytes > limits.max_buffer_size {
                return Err(TransformError::Degenerate(format!(
                    "threshold readback: {readback_bytes} bytes exceeds device limit {}",
                    limits.max_buffer_size
                )));
            }

            // Only point-associated thresholds consult cell offsets and connectivity.
            let point_topology = if association == Association::Point {
                let offsets_bytes = checked_storage_bytes(
                    dataset.cells.offsets.len(),
                    4,
                    device,
                    "threshold offsets",
                )
                .map_err(too_large)?;
                let connectivity_bytes = checked_storage_bytes(
                    dataset.cells.connectivity.len(),
                    4,
                    device,
                    "threshold connectivity",
                )
                .map_err(too_large)?;
                let offsets32: Vec<u32> = dataset
                    .cells
                    .offsets
                    .iter()
                    .map(|&offset| {
                        u32::try_from(offset).map_err(|_| {
                            TransformError::Degenerate(
                                "connectivity exceeds GPU u32 indexing".into(),
                            )
                        })
                    })
                    .collect::<Result<_, _>>()?;
                Some((offsets_bytes, connectivity_bytes, offsets32))
            } else {
                None
            };

            let (classify_x, classify_y, classify_stride) =
                dispatch_plan(cell_count, device).map_err(too_large)?;
            let max_dim = limits.max_compute_workgroups_per_dimension;
            let scan_x = (blocks as u32).min(max_dim);
            let scan_y = (blocks as u32).div_ceil(scan_x.max(1));
            if scan_y > max_dim {
                return Err(TransformError::Degenerate(
                    "threshold scan grid exceeded".into(),
                ));
            }

            let pipelines = &self.threshold;
            let mut pool = pipelines
                .pool
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            let in_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            let scratch_usage = wgpu::BufferUsages::STORAGE;
            let kept_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
            let staging_usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;

            let values_grew = pool.values.ensure(
                device,
                "threshold values",
                values_bytes,
                max_storage,
                in_usage,
            );
            let (offsets_grew, conn_grew) =
                if let Some((offsets_bytes, connectivity_bytes, _)) = &point_topology {
                    (
                        pool.offsets.ensure(
                            device,
                            "threshold offsets",
                            *offsets_bytes,
                            max_storage,
                            in_usage,
                        ),
                        pool.connectivity.ensure(
                            device,
                            "threshold connectivity",
                            *connectivity_bytes,
                            max_storage,
                            in_usage,
                        ),
                    )
                } else {
                    (false, false)
                };
            let flags_grew = pool.flags.ensure(
                device,
                "threshold flags",
                cell_bytes,
                max_storage,
                scratch_usage,
            );
            let scanned_grew = pool.scanned.ensure(
                device,
                "threshold scan",
                cell_bytes,
                max_storage,
                scratch_usage,
            );
            let kept_grew = pool.kept.ensure(
                device,
                "threshold kept",
                cell_bytes,
                max_storage,
                kept_usage,
            );
            let block_sums_grew = pool.block_sums.ensure(
                device,
                "threshold block sums",
                block_bytes,
                max_storage,
                scratch_usage,
            );
            let block_offsets_grew = pool.block_offsets.ensure(
                device,
                "threshold block offsets",
                block_bytes,
                max_storage,
                scratch_usage,
            );
            let staging_grew = pool.readback_staging.ensure(
                device,
                "threshold readback",
                readback_bytes,
                limits.max_buffer_size,
                staging_usage,
            );

            #[cfg(test)]
            let grew_count = u64::from(values_grew)
                + u64::from(offsets_grew)
                + u64::from(conn_grew)
                + u64::from(flags_grew)
                + u64::from(scanned_grew)
                + u64::from(kept_grew)
                + u64::from(block_sums_grew)
                + u64::from(block_offsets_grew)
                + u64::from(staging_grew);
            #[cfg(test)]
            pool.record_reallocations(grew_count);
            let _ = staging_grew;

            if values_grew || offsets_grew || conn_grew || flags_grew {
                pool.classify_group = ThresholdBufferPool::make_classify_group(
                    device,
                    &pipelines.classify_layout,
                    &pool.classify_uniforms,
                    &pool.values.buffer,
                    &pool.offsets.buffer,
                    &pool.connectivity.buffer,
                    &pool.flags.buffer,
                );
            }
            if flags_grew || scanned_grew || block_sums_grew {
                pool.scan_group = ThresholdBufferPool::make_scan_group(
                    device,
                    &pipelines.scan_layout,
                    &pool.scan_uniforms,
                    &pool.flags.buffer,
                    &pool.scanned.buffer,
                    &pool.block_sums.buffer,
                );
            }
            if block_sums_grew || block_offsets_grew {
                pool.totals_group = ThresholdBufferPool::make_totals_group(
                    device,
                    &pipelines.totals_layout,
                    &pool.totals_uniforms,
                    &pool.block_sums.buffer,
                    &pool.block_offsets.buffer,
                    &pool.total_buffer,
                );
            }
            if flags_grew || scanned_grew || block_offsets_grew || kept_grew {
                pool.scatter_group = ThresholdBufferPool::make_scatter_group(
                    device,
                    &pipelines.scatter_layout,
                    &pool.scan_uniforms,
                    &pool.flags.buffer,
                    &pool.scanned.buffer,
                    &pool.block_offsets.buffer,
                    &pool.kept.buffer,
                );
            }

            if !packed.is_empty() {
                queue.write_buffer(&pool.values.buffer, 0, bytemuck::cast_slice(&packed));
            }
            if let Some((_, _, offsets32)) = &point_topology {
                if !offsets32.is_empty() {
                    queue.write_buffer(&pool.offsets.buffer, 0, bytemuck::cast_slice(offsets32));
                }
                if !dataset.cells.connectivity.is_empty() {
                    queue.write_buffer(
                        &pool.connectivity.buffer,
                        0,
                        bytemuck::cast_slice(&dataset.cells.connectivity),
                    );
                }
                #[cfg(test)]
                pool.record_connectivity_upload();
            }

            write_uniform_words(
                queue,
                &pool.classify_uniforms,
                &[
                    cell_count as u32,
                    classify_stride,
                    (lower as f32).to_bits(),
                    (upper as f32).to_bits(),
                    u32::from(mode == ThresholdMode::Any),
                    u32::from(association == Association::Cell),
                ],
            );
            write_uniform_words(queue, &pool.scan_uniforms, &[cell_count as u32, scan_x]);
            write_uniform_words(queue, &pool.totals_uniforms, &[blocks as u32]);

            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gpu threshold"),
            });
            for (pipeline, group, x, y) in [
                (&pipelines.classify, &pool.classify_group, classify_x, classify_y),
                (&pipelines.scan, &pool.scan_group, scan_x, scan_y),
                (&pipelines.totals, &pool.totals_group, 1, 1),
                (&pipelines.scatter, &pool.scatter_group, scan_x, scan_y),
            ] {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("gpu threshold pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            }
            // Fuse total_count (4 bytes at offset 0) and compacted cell indices
            // (cell_count * 4 bytes at offset 4) into ONE submission and ONE readback.
            encoder.copy_buffer_to_buffer(
                &pool.total_buffer,
                0,
                &pool.readback_staging.buffer,
                0,
                4,
            );
            encoder.copy_buffer_to_buffer(
                &pool.kept.buffer,
                0,
                &pool.readback_staging.buffer,
                4,
                (cell_count * 4) as u64,
            );
            queue.submit([encoder.finish()]);

            let slice = pool.readback_staging.buffer.slice(..readback_bytes);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(10)),
                })
                .map_err(|e| too_large(GpuError::Readback(e.to_string())))?;
            rx.recv()
                .map_err(|e| too_large(GpuError::Readback(e.to_string())))?
                .map_err(|e| too_large(GpuError::Readback(e.to_string())))?;

            let result = {
                let data = slice.get_mapped_range();
                let words: &[u32] = bytemuck::cast_slice(&data[..readback_bytes as usize]);
                let kept = words[0] as usize;
                if kept > cell_count {
                    Err(TransformError::Degenerate(
                        "GPU threshold produced an out-of-range count".into(),
                    ))
                } else {
                    Ok(words[1..=kept].iter().map(|&cell| cell as usize).collect())
                }
            };
            pool.readback_staging.buffer.unmap();
            result
        }
    }
}

/// GPU-accelerated [`threshold`](crate::threshold): classification,
/// scan, and compaction run on the GPU; output assembly reuses the CPU
/// subset builder, so results match the CPU filter exactly (modulo the
/// documented `f32` bound rounding).
///
/// # Errors
///
/// Returns the same errors as the CPU filter plus GPU failures.
pub fn threshold_gpu(
    gpu: &GpuFlow,
    dataset: &DataSet,
    field_name: &str,
    association: Association,
    lower: f64,
    upper: f64,
    mode: ThresholdMode,
) -> Result<DataSet, TransformError> {
    let cells = gpu.threshold_cells(dataset, field_name, association, lower, upper, mode)?;
    for window in cells.windows(2) {
        if window[0] >= window[1] {
            return Err(TransformError::Degenerate(
                "GPU threshold produced unsorted or duplicate cell indices".into(),
            ));
        }
    }
    if cells.last().is_some_and(|&cell| cell >= dataset.cell_count()) {
        return Err(TransformError::Degenerate(
            "GPU threshold produced an out-of-bounds cell index".into(),
        ));
    }
    subset_indices(dataset, &cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threshold::threshold;
    use gpui_mesh::Field;

    fn gpu() -> Option<GpuFlow> {
        match GpuFlow::new() {
            Ok(gpu) => Some(gpu),
            Err(crate::gpu::GpuError::NoAdapter)
                if std::env::var_os("GPUI_REQUIRE_GPU").is_none() =>
            {
                None
            }
            Err(e) => panic!("GPU required: {e}"),
        }
    }

    fn grid() -> DataSet {
        let mut ds = DataSet::structured_grid("g", [6, 5, 4], [-1.0; 3], [0.25; 3]).unwrap();
        let values: Vec<f64> = ds
            .positions
            .iter()
            .map(|p| p[0] * 0.5 + p[1] - p[2] * 0.25)
            .collect();
        ds.point_data.push(Field::scalar("p", values));
        let cell_values: Vec<f64> = (0..ds.cell_count())
            .map(|cell| (cell % 7) as f64 / 7.0 - 0.4)
            .collect();
        ds.cell_data
            .push(Field::scalar("c", cell_values).on_cells());
        ds
    }

    fn assert_same(cpu: &DataSet, gpu: &DataSet) {
        assert_eq!(gpu.positions, cpu.positions, "positions differ");
        assert_eq!(gpu.cells.types, cpu.cells.types, "cell types differ");
        assert_eq!(gpu.cells.offsets, cpu.cells.offsets, "offsets differ");
        assert_eq!(
            gpu.cells.connectivity, cpu.cells.connectivity,
            "connectivity differs"
        );
        assert_eq!(gpu.point_data, cpu.point_data, "point data differs");
        assert_eq!(gpu.cell_data, cpu.cell_data, "cell data differs");
    }

    #[test]
    fn gpu_threshold_matches_cpu_point_and_cell() {
        let Some(gpu) = gpu() else { return };
        let ds = grid();
        for mode in [ThresholdMode::All, ThresholdMode::Any] {
            let cpu = threshold(&ds, "p", Association::Point, -0.2, 0.6, mode).unwrap();
            let gpu_ds =
                threshold_gpu(&gpu, &ds, "p", Association::Point, -0.2, 0.6, mode).unwrap();
            assert_same(&cpu, &gpu_ds);
        }
        let cpu = threshold(&ds, "c", Association::Cell, -0.3, 0.1, ThresholdMode::All).unwrap();
        let gpu_ds = threshold_gpu(
            &gpu,
            &ds,
            "c",
            Association::Cell,
            -0.3,
            0.1,
            ThresholdMode::All,
        )
        .unwrap();
        assert_same(&cpu, &gpu_ds);
        // Empty and full selections.
        for (lo, hi) in [(10.0, 20.0), (-100.0, 100.0)] {
            let cpu = threshold(&ds, "p", Association::Point, lo, hi, ThresholdMode::All).unwrap();
            let gpu_ds = threshold_gpu(
                &gpu,
                &ds,
                "p",
                Association::Point,
                lo,
                hi,
                ThresholdMode::All,
            )
            .unwrap();
            assert_same(&cpu, &gpu_ds);
        }
        // Masked points never match on either path.
        let mut masked = ds.clone();
        masked.point_data[0].valid = Some(
            (0..masked.point_count())
                .map(|point| point % 3 != 0)
                .collect::<Vec<_>>()
                .into(),
        );
        let cpu = threshold(
            &masked,
            "p",
            Association::Point,
            -10.0,
            10.0,
            ThresholdMode::Any,
        )
        .unwrap();
        let gpu_ds = threshold_gpu(
            &gpu,
            &masked,
            "p",
            Association::Point,
            -10.0,
            10.0,
            ThresholdMode::Any,
        )
        .unwrap();
        assert_same(&cpu, &gpu_ds);

        // Multi-block (> 4096 cells -> multiple scan blocks) and multi-chunk (> 256 blocks -> > 1,048,576 cells).
        let multi_block = DataSet::structured_grid("mb", [20, 20, 16], [0.0; 3], [0.1; 3]).unwrap();
        let mb_vals: Vec<f64> = (0..multi_block.cell_count())
            .map(|c| (c % 11) as f64)
            .collect();
        let multi_block = multi_block.with_field(Field::scalar("c", mb_vals).on_cells());
        assert!(multi_block.cell_count() > 4096);
        let cpu_mb = threshold(&multi_block, "c", Association::Cell, 3.0, 7.0, ThresholdMode::All)
            .unwrap();
        let gpu_mb = threshold_gpu(
            &gpu,
            &multi_block,
            "c",
            Association::Cell,
            3.0,
            7.0,
            ThresholdMode::All,
        )
        .unwrap();
        assert_same(&cpu_mb, &gpu_mb);

        // Multi-chunk SCAN_TOTALS_WGSL (> 256 * 4096 = 1,048,576 cells -> >= 257 blocks).
        // Build compact vertex cells so connectivity stays ~4.4 MB while exercising 260 blocks!
        let vertex_count = 260 * 4096 + 137;
        let positions = vec![[0.0, 0.0, 0.0]; 1];
        let offsets: Vec<u64> = (0..=vertex_count as u64).collect();
        let connectivity = vec![0u32; vertex_count];
        let types = vec![gpui_mesh::CellType::Vertex; vertex_count];
        let big = DataSet::new(
            "big",
            positions,
            gpui_mesh::Cells {
                types: types.into(),
                offsets: offsets.into(),
                connectivity: connectivity.into(),
            },
        )
        .with_field(
            Field::scalar(
                "c",
                (0..vertex_count).map(|i| (i % 5) as f64).collect::<Vec<_>>(),
            )
            .on_cells(),
        );
        let kept_gpu = gpu
            .threshold_cells(&big, "c", Association::Cell, 1.0, 3.0, ThresholdMode::All)
            .unwrap();
        let kept_cpu: Vec<usize> = (0..vertex_count)
            .filter(|&i| (1..=3).contains(&(i % 5)))
            .collect();
        assert_eq!(kept_gpu, kept_cpu);
    }

    #[test]
    fn pooled_capacity_grows_by_power_of_two_and_clamps_to_limit() {
        assert_eq!(next_power_of_two_capacity(0, 1024), 256);
        assert_eq!(next_power_of_two_capacity(4, 1024), 256);
        assert_eq!(next_power_of_two_capacity(256, 1024), 256);
        assert_eq!(next_power_of_two_capacity(257, 1024), 512);
        assert_eq!(next_power_of_two_capacity(700, 1000), 1000);
        assert_eq!(next_power_of_two_capacity(1000, 1000), 1000);
        assert_eq!(next_power_of_two_capacity(12, 64), 64);
    }

    #[test]
    fn gpu_threshold_reuses_pooled_buffers_and_skips_cell_connectivity_uploads() {
        let Some(gpu) = gpu() else { return };
        let ds = grid();
        // Cell-associated threshold must never upload offsets or connectivity.
        let first = gpu
            .threshold_cells(&ds, "c", Association::Cell, -0.3, 0.1, ThresholdMode::All)
            .unwrap();
        let (reallocs_after_first, conn_after_first) = gpu.threshold.stats();
        assert_eq!(
            conn_after_first, 0,
            "Association::Cell must skip connectivity uploads"
        );
        assert!(reallocs_after_first > 0);

        // Repeating on the same size must reuse all pooled buffers with zero reallocations.
        let second = gpu
            .threshold_cells(&ds, "c", Association::Cell, -0.3, 0.1, ThresholdMode::All)
            .unwrap();
        assert_eq!(first, second);
        let (reallocs_after_second, conn_after_second) = gpu.threshold.stats();
        assert_eq!(reallocs_after_second, reallocs_after_first);
        assert_eq!(conn_after_second, 0);

        // Point-associated threshold uploads topology, then reuses buffers on repeat calls.
        let pt1 = gpu
            .threshold_cells(&ds, "p", Association::Point, -0.2, 0.6, ThresholdMode::All)
            .unwrap();
        let (reallocs_pt1, conn_pt1) = gpu.threshold.stats();
        assert_eq!(conn_pt1, 1);
        let pt2 = gpu
            .threshold_cells(&ds, "p", Association::Point, -0.2, 0.6, ThresholdMode::Any)
            .unwrap();
        let (reallocs_pt2, conn_pt2) = gpu.threshold.stats();
        assert_eq!(reallocs_pt2, reallocs_pt1);
        assert_eq!(conn_pt2, 2);
        assert!(pt2.len() >= pt1.len());
    }
}
