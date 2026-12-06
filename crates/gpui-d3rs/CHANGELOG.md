# Unreleased

# 0.11.4

## Added

- D3.js v7 parity additions across modules:
  - `hierarchy`: Wang et al. $O(N)$ front-chain tangent circle packing
    (`pack_siblings`, `pack_enclose`, padded `PackLayout`),
    `TreemapTileMethod::{Squarify, Resquarify, Binary, Slice, Dice, SliceDice}`
    with inner/outer padding, `stratify`, `ancestors`, `descendants`,
    `leaves`, `links`, `path`, `find`, `each_before`, `each_after`.
  - `shape` & `chord`: tangent `Arc::corner_radius` and `pad_radius`,
    `PathBuilder::arc_to`, `Path::round`, `Path::from_svg_path`,
    `ChordLayout::directed`/`transpose`, and `RibbonGenerator::arrow_head_radius`.
  - `array` & `scale`: Shewchuk `Adder`/`fsum`/`fcumsum`, `quickselect`,
    `blur_1d`/`blur_2d`, `mode`, `rank`, `least`, `greatest`, `bisect_center`,
    `flat_group`, `flat_rollup`, `transpose`, `permute`, `zip`, `range`,
    `IdentityScale`, `RadialScale`, and `PiecewiseScale`.
  - `color` & `interpolate`: CSS4 `D3Color::parse` / `FromStr`, `Cubehelix`,
    `Oklab`, `Oklch`, `observable10`/`set1..3`/`dark2`/`paired`/`accent`/
    `pastel1..2`/`cividis`/`yl_gn_bu`/`yl_or_rd`/`warm`/`cool`/`sinebow`/
    `greys` palettes, `interpolate_hue`, `interpolate_rgb_gamma`,
    `interpolate_rgb_basis`, `interpolate_cubehelix_long`, and
    `interpolate_round_f64`.
  - `format` & `time`: `precision_fixed`/`precision_prefix`/`precision_round`,
    `q/r/R/Q` SI prefixes, `TimeFormat::parse`, `utc_parse`, `iso_parse`,
    and multi-step UTC calendar `TimeScale::time_ticks`/`nice`.
  - `geo`, `force`, `brush`, `zoom`: `EqualEarth` and `NaturalEarth1`
    projections, `geo_circle`, antimeridian-aware spherical `geo_bounds`/
    `geo_contains`/`geo_area`/`geo_centroid`, `ForceManyBody::barnes_hut`,
    `Simulation::find`, `BrushMode::{TwoD, X, Y}`, `ZoomTransform`, and
    wasm-safe `timer` with `timer_flush`.
- Distinct per-series `ScatterConfig::id`, `ScatterConfig::point_symbol`,
  `LineConfig::id`, `render_scatter_vello_with_id`, `render_line_vello_with_id`,
  and `DensityEstimator::contours` / `contours_weighted` / `contours_from_grid`.

## Fixed

- Fixed `DensityEstimator` double bandwidth division and out-of-range index
  overflow; fixed bidirectional open-boundary Marching Squares tracing and
  saddle cases 5 & 10 disambiguation; fixed `HeatmapElement` `width == 1`
  underflow and Y-axis orientation; fixed `add_circle_to_path` to 4 cubic
  Bézier quadrants; fixed `HierarchyNode::count`/`height`, `StackOrder` /
  `StackOffset::Wiggle`, `RibbonGenerator` winding & self-chords, global
  Sankey scaling & cycle breaking, Voronoi closed `'Z'` paths,
  `interpolate_zoom` pure-pan endpoint, `format_si` significant figures,
  `QuadTree::cover` overflow & depth cap, and `ForceCollide` zero-radius
  handling.

## Performance

- Pooled `(wgpu::Texture, wgpu::Buffer, Vec<u8>)` in `GpuSceneSnapshotter`
  with fused premultiply + `RGBA -> BGRA` swizzle; called `window.drop_image`
  on `MeshSceneElement` fallback eviction; added `Weak::ptr_eq` cached GPU
  mesh compute inputs and 32 MiB chunked `MAP_READ` staging.
- Eliminated dead 2× `triangle_indices` prefix and upgraded `MeshBvh` to
  in-place 16-bin SAH (200k triangles: `113.8 ms` -> `83.8 ms`, 1.36×);
  upgraded `MarchingTriangles` to $O(T \log B + K)$ zero-inner-alloc stack
  Sutherland–Hodgman (200k triangles: `20.38 ms` -> `8.44 ms`, 2.41×);
  flattened `TriGridIndex` to CSR; upgraded `DensityEstimator` to
  $O(N + WH)$ bilinear binning + 4-pass separable blur; accelerated
  `ForceCollide` via `QuadTree`, `TreeLayout` to linear $O(N)$,
  `quantile`/`median` to $O(N)$ `select_nth_unstable_by`, and
  `wrap_source_line` to $O(W)$.

# 0.11.3

## Fixed

- Preserve red and blue channels when exporting GPU surfaces through GPUI image frames.
- Share the Spinorama palette between GPU surfaces and CPU colorbars; correct colorbar direction.

# 0.11.2

## Added

- Byte budgets with retained/high-water/statistics and trim hooks for
  the software mesh-image cache, the glyph raster and chart-text
  layout caches, and the thread-local path scratch (previously
  count-capped or retained their largest-ever allocation; the image
  cache alone could pin ~512 MiB).
- Tick-label cache activity counters (`tick_label_cache_stats`).

## Changed

- Standalone device creation no longer forces
  `PowerPreference::HighPerformance`; the system/host chooses the
  adapter (shared-device paths are unaffected).

# 0.11.0

# 0.10.47

## Added

- `ContourConfig::value_range(min, max)`: fixed value range for
  heatmap color normalization, honored by both the GPUI quad
  heatmap and the Vello heatmap scene. Default (`None`) keeps
  normalizing over the data's own min/max.

## Fixed

- Vello heatmap cells are expanded by half a pixel so abutting
  rects no longer leave anti-aliased hairline seams (a fine mesh
  over smooth fields).

# 0.10.46

## Added

- `AxisConfig::ticks_inside` (builder `with_ticks_inside`): draws tick
  marks inside the plot area, Plotly `ticks="inside"` style, for bottom,
  left, and right axes. Labels remain outside the plot. Default remains
  outside ticks.

# 0.10.19

## Fixed

- Added the missing hexbin axis ticks: 6px outward tick marks on both log
  axes (as in `d3.axisBottom`/`d3.axisLeft`), pushed the x tick labels below
  the marks, and added the official bold "Carats" / "$ Price" axis titles.
- Matched `ClusterLayout` to d3-hierarchy's cluster: leaves share the maximum
  radius regardless of depth (height `1 + max child`, inverted), the angular
  extent keeps d3's half-separation padding, and leaf separation is queried as
  `separation(node, previous)` so depth-relative separations use the current
  depth. Verified bit-exact against an independent d3.cluster transcription
  on the full 252-node Flare hierarchy (max angle drift 1.8e-15).
- Matched `TreeLayout` breadth normalization to d3-hierarchy's tree second
  walk (extreme nodes padded by half a separation unit), so radial tidy trees
  no longer stack the first/last leaf at the wrap angle.
- Rebuilt the radial tree/cluster showcase on the full Flare dataset with the
  official `@d3/radial-tree/2` / `@d3/radial-cluster/2` pipeline (ascending
  sort, `size([2π, radius])`, radial separation, exact `linkRadial`
  bumpRadial cubics, official canvas dimensions) with spoke-oriented labels
  for every node (leaves outward, internal nodes inward, baseline flipped on
  the left half).
- Wired the previously orphaned Hershey vector-font module into
  `d3rs::text::vector_font` and used its arbitrary-rotation stroke text for
  the radial labels (filled GPUI text cannot rotate); added a tested
  `examples::radial_tree::labels` mapping for the official placement rule.

## Added

- Split the `surface3d` paint path into camera/cull/tessellate/submit stages
  with pure helpers and cache tests.
- Added clone-free quadtree accessors and NaN-safe `total_cmp` sorts.
- Made the d3rs-showcase follow UI themes: new `chart_colors` helper reads
  chart chrome from the active theme and lightness-adapts data ink while
  keeping d3 hues (dark default passes through unchanged), `render_axis`
  is wired via `UiAxisTheme`, turbo/viridis/heat ramps adapt with
  `ink_scale`, and the sidebar gained a visible theme toggle cycling all
  variants.
- Added world-anchored SDF text billboards for the wgpu 3D renderers
  (`gputext::billboard`, GPU-text Phase 4b): one shared instanced-quad pass
  over a once-per-process Sans SDF atlas, with constant-screen-size scaling
  via `Camera3D::world_per_screen_px`. `Surface3DConfig::billboard_labels`
  moves axis ticks/titles into the GPU pass (colorbar stays screen-space);
  `SphereGalleryConfig::billboard_labels` (+ `label_size_px`) renders the
  long-dormant item labels under their spheres. Both default off; the
  headless-QA capture paths stay label-free so baselines are unchanged.
  Metal billboards deferred (Metal keeps screen-space text).
- Cartesian 3D axes now use d3-style nice ticks with plain numeric labels
  for generic linear data without explicit ticks (previously the audio
  fallbacks applied: off-range log-frequency ticks, a single 30° step, a
  single dB step). Explicit `x/y/z_ticks` and log-frequency data keep the
  exact audio formatting (kHz, degrees, dB); one shared tick plan feeds
  labels, paint positions, and grid majors.
- Added a runtime readback-blit fallback for 3D scenes on renderers without
  wgpu custom draws (notably macOS Metal, which silently drops them): the
  surface and sphere elements now paint an offscreen render plus image blit
  when `WgpuCustomDraw` cannot dispatch, instead of showing an empty frame.
  Previously the surface mesh and gallery spheres never reached the screen
  on Metal at all. Cache-keyed (static scenes blit for free; rotation
  re-renders per frame), never engaged on wasm, and label collection stays
  gated so Metal keeps screen-space axis text.

## Fixed

- Fixed empty vello charts on Retina Macs: the Metal backend now composites
  its GPU raster through the sprite atlas (same delivery as the CPU
  backend) instead of a mid-frame drawable upload that never survived to
  presentation; retired the `vello2d::metal_draw` module.
- Replaced panic-prone `partial_cmp().unwrap()` sorts across array/scale
  modules.
- Matched transverse Mercator to d3-geo's recenter composition (user
  `rotate([λ, φ, γ])` acts as internal `[λ, φ, γ + 90]`, `center([lon, lat])`
  as internal `[-lat, lon]`), fixing projection, inversion, clipping, and
  `fitSize`/`fitExtent` for rotated/transverse maps.
- Fixed circle-clip bounds for complement (counterclockwise) polygons to
  emit the clip-circle outline like d3, and fixed `polygon_contains`
  winding for near-degenerate antimeridian slivers (unguarded cartesian
  normalization, matching d3).
- Set resample precision to d3's default (`delta2 = 0.5`, as documented)
  and corrected the `cos(30°)` transcription by 1 ulp; all per-projection
  `fitSize`/`fitExtent` cases now match d3-geo 3.1.1 to 1e-9.

## Performance

- Added a `mesh::buffer_diff` module (`upload_differs`,
  `BufferUploadCache`) that gates per-frame `queue.write_buffer` uploads in
  the wgpu renderers on byte changes, with a golden equivalence test
  pinning skip-vs-full-upload equality.

## 0.9.15 - 2026-08-23

### Performance

- Removed the legacy GPU2D readback/re-upload renderer and retained Vello element and mesh-compute state across frames.
- Added allocation-contract coverage for the retained renderer path.

# 0.9.14

## Features

- Added deterministic Vello scene builders for ordinary chart marks and
  library-owned renderer selection for line, bar, grouped-bar, scatter,
  contour, contour-band, and heatmap rendering.

## Fixes

- Matched Vello contour fill, discontinuity splitting, and smoothing behavior
  to the legacy renderer, and added even-odd and annular-wedge scene commands.

# 0.9.13

## Features

- Added basis, cardinal, Catmull-Rom, monotone-X, and natural line curves with validated configuration and native Python bridge coverage.
- Exposed executable native command coverage for the current public algorithm and interaction modules, including geometry, layouts, selection, brush, drag, transition, and zoom state.

## Fixes

- Preserved line style and curve configuration through GPU 2D rendering and showcase paths.

## Performance

- Replaced one-thread-per-timer scheduling with a shared D3 timer scheduler;
  applications can register a UI-thread dispatcher for timer callbacks.
- Added a pixel-area budget to GPU 3D surface readback before creating the
  CPU-backed `RenderImage`.
- Reused per-size GPU resolve/readback buffers for surface frames, and added
  bounded/cancellable CSV, TSV, DSV, and TopoJSON parsing entry points.

# 0.9.9

## Features

- Added Gregorian month and year interval arithmetic and calendar-aware time
  ticks.
- Added SVG endpoint-parameterized elliptical arc flattening with exact path
  bounds.
- Added radial curve interpolation.
- Added polygon-level antimeridian preclip buffering and reconnection.

## Fixes

- Implemented contour-apportioned tidy-tree layout and recursive depth updates
  for attached subtrees.
- Updated the 3D surface example for Rust 1.97 Clippy compatibility.

# 0.8.5

## Breaking Changes

- Corrected geographic projection `center()` semantics to match D3.js:
  `.center(lon, lat)` is now applied as a **post-projection planar offset**,
  not as a pre-projection angular offset. Mercator, Orthographic,
  Stereographic, and Transverse Mercator projections with non-zero centers now
  produce different (correct) results.

## Features

- Added JS golden generator `golden/geo/generate_projections_angles.js` and
  generated `golden/geo/projections_angles.json`.
- Added Rust golden test `test_geo_projections_angles_golden` covering all five
  geographic projections at varied center and rotation angles.

## Fixes

- Fixed Mercator, Orthographic, Stereographic, and Transverse Mercator
  projections for non-zero centers and rotations.
- Fixed Conic Equal-Area inverse projection to use proper rotation inversion
  and the planar center offset.
- Removed the static geographic clip rectangle from Mercator and
  Equirectangular projections. Mercator now clamps input latitude to the Web
  Mercator limit to keep projected y finite. This eliminates diagonal closing
  chords and blank strips when cylindrical projections are rotated or centered.
- `GeoPath` no longer draws a redundant closing edge for polygon rings whose
  last vertex duplicates the first.
- Improved `GeoPath` antimeridian handling for cylindrical projections: rings
  are cut at periodic boundary crossings, full-width polar caps keep their
  boundary edges, and each sub-piece is normalized to the visible world copy.
  This removes horizontal closing chords across rotated or centered maps while
  preserving fills down to the Mercator pole clamp.

# 0.7.4

## Features

- Fixed Versor Mercator horizontal-streak regression: cylindrical projections
  now clip geometries to a rectangular geographic extent before projecting,
  preventing degenerate closing chords across the map.

## Tests

- Added `golden/geo/path_cylindrical.json` with Mercator/Equirectangular path
  cases (including the south-pole clip regression) and a corresponding golden
  test `test_geo_path_cylindrical_golden`.

# 0.7.3

## Features

- Spinorama demo now solves its shell layout with `gpui-builder` and uses the
  design system for spacing and typography.
- Added design-aware GPUI config helpers for axes, grids, legends, glyph text,
  GPU 2D/3D surfaces, and common shape defaults.
- Spinorama CEA2034 and horizontal/vertical SPL legends can hide or show their
  corresponding curves. Horizontal and vertical SPL plots now use discrete line
  legend entries by angle instead of a contour-style color scale.

## Fixes

- Fixed GPU 3D contour surface, isoline, and grid-line rendering artifacts so
  clipped segments do not connect across gaps and grid lines stay behind the
  surface.
- Made 3D surface isolines depth-aware so foreground surface geometry occludes
  far-side contour strokes.
- Fixed spinorama frequency plot X-axis alignment when a secondary DI axis is
  present, and centered line legends within their legend panels.
- Made spinorama horizontal/vertical SPL signed-angle traces easier to inspect:
  negative angles are rendered as dashed high-contrast lines with matching
  legend markers so overlapped `-60°` and `60°` traces can be toggled
  independently.
- Spinorama horizontal/vertical SPL plots now include a `0°` on-axis fallback
  from CEA2034 data when the directivity trace set does not expose one.
- Aligned spinorama legend line markers with the middle of their labels.
- Updated the d3rs showcase to inherit theme and design tokens for text and UI
  chrome outside the color demo.

## Performance

- Contour and contour-band elements now build their fill/stroke paths in
  `prepaint` and cache them for `paint`, avoiding repeated path construction
  each frame.
- Line types precompute segment geometry so render loops do not re-derive it.

# 0.7.0

## Breaking Changes

- `d3rs::fetch` parsing is now `Result`-first: `parse_csv`, `parse_tsv`,
  `parse_dsv`, `DsvParser::parse`, and `DsvParser::parse_rows` return
  structured `DsvParseError` values instead of silently returning empty data on
  malformed input.

## Features

- Added explicit lossy helpers (`parse_csv_lossy`, `parse_tsv_lossy`,
  `parse_dsv_lossy`, `DsvParser::parse_lossy`, and
  `DsvParser::parse_rows_lossy`) for D3-compatible demo paths.
- Added `ColumnPolicy::Strict` for header/row width validation plus empty and
  duplicate header rejection.
- DSV parsing now handles quoted newlines and CRLF input while reporting line,
  column, byte offset, and structured error kinds.

## Fixes

- `CsvOptions::default()` now matches `CsvOptions::new()` instead of disabling
  empty-line skipping and value trimming.

# 0.6.9

## Features

- `gpu3d::Lines3DElement`: new GPUI element rendering line / polygon scenes via CPU projection (`Camera3D::project_to_screen`) + `gpui::PathBuilder`. Same orbit / pan / zoom semantics as `Surface3DElement` through a shared `Lines3DState` (`Rc<RefCell<_>>`); parents wire mouse handlers to drive the embedded `OrbitControls`. Designed for sparse 3D scenes (~50 vertices) where a full wgpu pipeline would be overkill.

## Fixes

- **voronoi_airports example**: track `math-delaunay` API change — `triangles` and `halfedges` are now methods, not public fields. Updated callsites to use `.triangles()` / `.halfedges()`. Unblocks workspace compile.

# 0.6.8

## Features

- Added 3d lines with wpgu support

# 0.6.7

## Features

### Stroke dash array support for line rendering

- Added `StrokeDashArray` enum with predefined patterns (`Dotted`, `Dashed`,
  `DashDot`) and `Custom(Vec<f32>)` for arbitrary dash/gap sequences.
- Added `dash_array` field to `LineConfig` and a `.dash_array()` builder method.
- `render_line` now walks along line segments and splits them into dash/gap
  sub-segments when a pattern is set. The pattern state carries continuously
  across segments for seamless dashing.
- Re-exported `StrokeDashArray` from `shape::mod` and `lib.rs` prelude.

# 0.6.6

## Features

- Sphere gallery: GPU-rendered 3D sphere gallery with Metal shaders
- Legend rendering module (`legend/`)
- Voronoi stippling Observable example

## Fixes

- Fixed geo path clipping
- Fixed segfaults when data contains NaN
- iOS rendering support

# 0.6.5

## Features

- Sankey diagram layout engine
- 13 new Observable examples (ridgeline, sunburst, parallel sets, star map, etc.)
- Versor dragging for geo projections

## Fixes

- Voronoi rendering fixes
- NaN/error tolerance in plot rendering
- Dead code cleanup and clippy lints

# 0.6.4

## Features

- Observable examples framework (hexbin, pie, donut, line, stacked bar/area, streamgraph, chord, force-directed, box plot)
- Chord diagram layout
- Hexbin aggregation module

## Fixes

- Force simulation clamping during interpolation
- Log scale improvements
- Stack layout fixes

# 0.6.1

## Features

- Upgraded wgpu to latest version
- Split autoeq UI from UI Kit into standalone crate

## Fixes

- Clippy lints and formatting cleanup

# 0.6.0

- Initial release after crate reorganization (renamed from internal paths to `gpui-d3rs`)
- D3.js-inspired scales (linear, log, band, time, color)
- Shape rendering (line, bar, scatter, arc, pie, area, contour, heatmap)
- GPU-accelerated 2D and 3D rendering
- Axis and grid rendering
- Force-directed graph layout
- Delaunay triangulation
- Golden test infrastructure for D3.js compatibility
