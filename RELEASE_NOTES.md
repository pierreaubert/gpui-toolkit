# gpui-toolkit 0.12 — Release Notes

0.12 is a focused correctness, API-soundness, and zero-copy performance release
following `0.11.8`. It introduces four targeted breaking API fixes alongside a
sweep of bug fixes across visualization, 3D mesh I/O and transforms, UI-kit
interactions, audio metering, text layout, Python runtime caching, and Linux
compilation. All 39 workspace crates and Python package metadata move in
lockstep to `0.12.0`.

- Docs: `README.md`, `TUTORIAL.md`, `WHATSNEW.md`, `CHANGELOG.md`, per-crate
  `CHANGELOG.md`
- Previous release notes: `RELEASE_NOTES_0.11.md`, `RELEASE_NOTES_0.10.md`
- Live demos and snapshot gallery: <https://gpui-toolkit.spinorama.org/>
- Release policy and lanes: `RELEASE.md`

## Breaking changes

- **`gpui-ui-kit` — `Wizard::new` requires an explicit `ElementId`**:
  `Wizard::new(id: impl Into<ElementId>)` now takes a caller-provided stable
  element ID namespace, and `impl Default for Wizard` has been removed.
  Previously a global atomic counter minted a fresh ID per construction,
  resetting hover/active and keyed state on every parent re-render.
- **`gpui-d3rs` & `gpui-px` — `HeatmapData::values` is now `Arc<[f64]>`**:
  `HeatmapData::values` changed from `Vec<f64>` to `Arc<[f64]>`, and
  `HeatmapData::new` now accepts `values: impl Into<Arc<[f64]>>`.
  `HeatmapChart::build()` now shares its `Arc<[f64]>` grid into `HeatmapData`
  without copying. Callers passing `Vec<f64>` to `HeatmapData::new(...)` stay
  source-compatible; struct literals and direct `Vec<f64>` accesses on
  `.values` must adapt to `Arc<[f64]>`.
- **`gpui-macos-platform-view` — `MacPlatformViewFrame::id` is now
  `SharedString`**: `MacPlatformViewFrame::id` and the internal frame store
  changed from `String` to `gpui::SharedString` to avoid per-frame heap
  allocations when recording platform-view frames.
- **`gpui-dataset-transformation` — `write_obj` and `write_ply` return
  `Result<String, String>`**: `write_obj(&DataSet)` and `write_ply(&DataSet)`
  now run `DataSet::validate()` and return `Result<String, String>` instead of
  infallible `String`, matching `write_stl`.

## Visualization and charts (`gpui-d3rs`, `gpui-px`)

- **D3.js parity fixes (`gpui-d3rs`)**: aligned tick step thresholds with D3
  and expanded golden-tick comparisons; matched D3 `Arc` parallel padding,
  corner radius, and apex geometry; removed alpha scaling from `ForceCollide`
  and added predictive velocity plus deterministic LCG jiggle to `ForceLink`.
- **GPU/CPU parity (`gpui-d3rs`)**: shared a canonical 10-anchor colormap
  palette between CPU and GPU offscreen rendering, and replaced approximate
  WGSL `finite()` guards with exact `f32::MAX` literals across 2D, 3D, and
  compute shaders.
- **High-level charts (`gpui-px`)**: eliminated the `to_vec()` copy in
  `HeatmapChart::build()`; aligned colorbar SVG gradient stops and scaled right
  margins with label width across colorbar, contour, and isoline exports; and
  validated `Treemap` padding in `build()` so invalid padding fails eagerly to
  match `layout()`.

## Mesh and dataset transforms (`gpui-mesh`, `gpui-dataset-transformation`)

- **Hardened surface I/O and boundary extraction**: `read_stl`, `read_obj`, and
  `read_ply` now validate declared vertex/triangle counts against input size
  before allocating (blocking hostile header allocation aborts), reconcile
  header counts against parsed body lines, guard face-index arithmetic against
  overflow, and run `DataSet::validate()` so non-finite vertices and
  out-of-range indices are rejected. In `gpui-mesh`, `boundary_triangles` and
  `surface_chunks` skip malformed cells whose node count disagrees with their
  `CellType` instead of panicking on unvalidated datasets.
- **Geometric and flow transform fixes**: `smooth()` now traverses 1-skeleton
  edges of volume cells; `ftle()` rejects non-exact `t0` sample times; and
  `Plane::crossing` / `Plane::lerp` are overflow-safe.

## UI components and workflow canvas (`gpui-ui-kit`)

- **Streaming, layout, and input correctness**: `MarkdownStreamBuffer` snaps
  scan offsets to UTF-8 char boundaries; `Resizable` prevents stuck hover drags
  and bounds its drag-state map; `CommandPalette` ignores `Enter` activation
  when the selected index is filtered out; `Combobox` lowercases ASCII queries
  correctly for non-ASCII label fallback; and `Notification` / `Toast` buttons
  use `on_click` press tracking.
- **Workflow canvas**: prevented stuck drags when the mouse is released outside
  the canvas, synced viewport dimensions from canvas bounds for paste
  centering, and scaled port hit-test radius by zoom level and active theme.
- **Idle/render allocations**: avoided redundant `Scene2D` deep clones on idle
  and render paths, pinned by a new allocation contract test.

## Audio, text layout, platform bindings, and Python runtime

- **`gpui-audio-kit` & `gpui-au`**: keyed the `Meter` label cache by
  stack-formatted strings to prevent cache collisions and thrashing; zeroed
  trailing channel slots on short `MeterFifo` frames; and documented the
  real-time locking conditions for `gpui-au` parameter FFI.
- **`gpui-pretext`**: bypassed the single-segment fast path for `SoftHyphen`
  and `HardBreak` segments, and rewound the cursor to the pending break on
  greedy line-walk overflow.
- **`gpui-python-runtime`**: skipped `MeshPlot` address caching on
  error-fallback renders, bounded the default surface axis cache with a static
  ramp, and removed an unreachable duplicate branch in `with_node_mut`.
- **Platform bindings**: fixed Linux compilation in `gpui-linux-foreign`
  (Wayland and X11 bindings) alongside the `SharedString` frame-ID optimization
  in `gpui-macos-platform-view`.

## Upgrading from 0.11

- **Version bump**: update workspace and consumer `gpui-*` crate requirements
  from `"0.11"` to `"0.12"`.
- **Migrate breaking APIs**:
  - `Wizard::new()` / `Wizard::new().id("my-wizard")` ->
    `Wizard::new("my-wizard")`.
  - `HeatmapData { values: vec, .. }` -> `HeatmapData { values: vec.into(), .. }`
    (or pass `Vec<f64>` / `Arc<[f64]>` to `HeatmapData::new(...)`, which
    remains source-compatible).
  - `MacPlatformViewFrame::id`: use `SharedString` methods (e.g. `.as_str()`)
    instead of `String`-only APIs.
  - `write_obj(&dataset)` / `write_ply(&dataset)`: handle the returned
    `Result<String, String>` (e.g. with `?`).
- **MSRV**: remains Rust `1.100`.
