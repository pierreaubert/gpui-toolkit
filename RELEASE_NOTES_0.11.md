# gpui-toolkit 0.11 — Release Notes

0.11 upgrades the workspace to the Zed v1.25.2 GPUI stack with retained-frame
rendering, expands the UI, charting, 3D mesh, and platform/mobile surfaces, and
culminates in the `0.11.8` lockstep hardening release across all 39 workspace
crates and Python package metadata.

- Docs: `README.md`, `TUTORIAL.md`, `WHATSNEW.md`, `CHANGELOG.md`, per-crate
  `CHANGELOG.md`
- Previous release notes: `RELEASE_NOTES_0.10.md`
- Live demos and snapshot gallery: <https://gpui-toolkit.spinorama.org/>
- Release policy and lanes: `RELEASE.md`

## GPUI v1.25.2 stack and retained-frame rendering

The GPUI dependency family (`sotf-3rdparties`, pinned per-revision) moved to
the Zed v1.25.2 snapshot with retained-frame rendering ported from
`longbridge/gpui-fast`:

- Unchanged views replay their previous frame output instead of rebuilding,
  re-laying out, and repainting; Taffy layout nodes and text measurements
  survive between frames, and lists scroll by replaying rows.
- Measured steady-state improvements: one-change panel grid `179 us` vs
  `428 us` from scratch; showcase `Table` refresh `523 us` vs `1272 us`
  (`qa/perf/20261107-retained-frames-paired.json`).
- `AccessibilityTree::needs_register` avoids unnecessary `global_mut` writes on
  unchanged registrations so retained views are not invalidated every frame.
- `GPUI_VIEW_RETENTION=0` restores the previous drawing model when needed.

## UI-Kit: editors, upgraded Markdown, virtualization, and accessibility

- **TextEditor, CodeEditor, and incremental syntax highlighting**: added a
  zero-C-dependency `syntax` highlighter (`LineStateLexer` across 15 languages
  with 2-byte per-line convergence) and virtualized multi-line `TextEditor` /
  `CodeEditor` backed by an `Arc`-shared B-tree `TextRope`, multi-cursor and
  column-box `SelectionSet`, coalesced delta `History`, `WrapMap`, `FoldMap`,
  regex find/replace, wavy `EditorDiagnostic` squiggles, and
  `CompletionProvider` (100k-line buffers render in `< 1 ms`).
- **Upgraded `MarkdownView`**: single-pass cached `pulldown-cmark`
  `Arc<MarkdownDocument>`, GFM alerts (`[!NOTE]`..`[!CAUTION]`), aligned
  natural-width tables, interactive task checkboxes (`toggle_markdown_task`),
  syntax-highlighted fenced code blocks with Copy button, pure-Rust inline and
  stacked-box LaTeX math, native `Scene2D` Mermaid diagrams (`flowchart`,
  `sequenceDiagram`, `stateDiagram-v2`, `xychart-beta`), `ImageView` +
  `Lightbox`, and streaming `MarkdownStreamBuffer` (keeping `Markdown` and
  `parse_markdown` backwards-compatible).
- **Table virtualization and editing polish**: automatic `gpui::uniform_list`
  virtualization for tables over 64 rows (`table_sort_10k`: `213.6 ms` ->
  `1.42 ms`, 150x faster), `Table::with_shared_rows` (`Arc<[T]>`), stable row
  keys via `Table::keyed_by`, extended grapheme-cluster editing via
  `unicode-segmentation`, retained IME marked text, exact closed-form
  analytical `Spring` solver, `ScrollArea` scrollbars, `Dialog` viewport caps
  and Escape handling, `FocusGroup` styling and initial focus, monospace theme
  font family, and native accessibility roles/names for `Select`, `Combobox`,
  and `ButtonSet`.

## D3.js v7 parity, `gpui-px` express charts, and `gpui-spinorama`

- **`gpui-d3rs` D3.js v7 parity and performance**: added Wang et al. O(N)
  tangent circle packing (`pack_siblings`, `pack_enclose`), all six treemap
  tiling methods, `stratify` and hierarchy traversals, tangent
  `Arc::corner_radius` / `pad_radius`, directed/arrow chords, Shewchuk `fsum` /
  `quickselect` / `blur_1d` / `blur_2d`, `IdentityScale` / `RadialScale` /
  `PiecewiseScale`, CSS4 color parsing with `Cubehelix` / `Oklab` / `Oklch` and
  new palettes, `EqualEarth` and `NaturalEarth1` projections with spherical
  geometry ops, Barnes-Hut `ForceManyBody`, 2D/X/Y `Brush`, `ZoomTransform`,
  and wasm-safe `timer`. Upgraded `MeshBvh` to in-place 16-bin SAH (1.36x
  faster), `MarchingTriangles` to stack Sutherland–Hodgman (2.41x faster),
  `DensityEstimator` to bilinear binning + separable blur, and added
  byte-budgeted caches across mesh images, glyphs, and text layouts.
- **`gpui-px` express charts**: added 19 Plotly Express-style builders under
  `gpui_px::express` (`histogram`, `violin`, `ridgeline`, `hexbin`,
  `density_contour`, `voronoi`, `sankey`, `chord`, `network`, `sunburst`,
  `icicle`, `pack`, `tree`, `dendrogram`, `polar`, `radar`, `choropleth`,
  `scatter_geo`, `line3d`, `scatter3d`, `surface_isometric`, and `facet_grid`),
  expanded `ScaleType` (`LogBase`, `Symlog`, `Pow`, `Sqrt`, `Time`) and
  `ColorScale`, added grouped/stacked/percent bars, horizontal bars,
  streamgraphs, chart annotations, error bars, custom tick formatters, hover
  tooltips, and shared `Arc<[f64]>` grid storage.
- **`gpui-spinorama`**: reached parity with Python Spinorama plots with 3D
  plots, interior ticks, raster contour rendering, minimum marker spacing, and
  an offline image renderer.

## 3D mesh data model, transforms, and GPU pipelines

Across `gpui-mesh`, `gpui-dataset-transformation`, and `gpui-scene3d` (with
matching `gpui_toolkit.mesh` Python bindings):

- Added rectilinear and curvilinear grids, polygon cells, composite
  multiblock/AMR datasets, time-series sampling, appended and zlib-compressed
  VTU I/O, STL/OBJ/PLY surface I/O, PVD collections, and typed VTU errors.
- Added portable GPU threshold and compute residency pipelines, scalar-only GPU
  updates, streaming movie export, validity-mask preservation across filters,
  direct polyhedral `clip_halfspace` for `Hexahedron`/`Wedge`/`Pyramid` cells
  with interior-face cancellation, and an 8x8x8 macro-grid with exact
  barycentric box overlap testing in `VolumeRenderer` (4.6x–5.3x speedup on
  oversized tetrahedra).

## Platforms, native embedding, and Python mobile

- **`gpui-macos-platform-view`**: new crate for embedding AppKit `NSView`s
  beside or below GPUI content on macOS with lifecycle, focus, per-frame
  reporting, `VerticalStack`, and a JSON C ABI.
- **Python mobile hosts**: added `gpui-python-mobile-ios` and
  `gpui-python-mobile-android` (embedded CPython hosts), embedded mobile
  session transport, a `python-mobile` scaffolder template, the Signal Lab
  mobile example, and ~30% faster Python redraws.
- **Mobile, desktop, and foreign-parent polish**: adopted the iOS `UIScene`
  lifecycle with transparent window support and foreign-parent keyboard
  handling; added tvOS Siri Remote Select activation; preserved Python state
  and text glyphs across Android activity/surface recreation; migrated
  foreign-parent FFI away from the borrowed-pointer `EditorRegistry` to owned
  registry tokens; added a common frame scheduler with thermal policy; and
  wired Linux Wayland/X11 integration fixes.

## 0.11.8 hardening and release contract

The `0.11.8` release-readiness pass hardened every crate without adding new
product features:

- **FFI, real-time, and GPU lifecycle safety**: replaced `gpui-au`'s
  audio-thread `Mutex<HashMap>` with a wait-free 256-slot atomic hazard table;
  moved `gpui-ios` to main-thread value-snapshot `IosDisplay` and
  `ffi_boundary` panic guards; enforced `ThreadBound<GpuContext>`,
  `jni_boundary` guards, and asset manifest path validation in `gpui-android`;
  added `window.drop_image` retirement queues across `Surface3DElement`,
  `SphereGalleryView`, QR raster caches, and `ComponentLab`.
- **Stack and complexity bounds**: iterative Sankey cycle detection and
  iterative `QuadPoint` drop survive 2 MiB worker stacks; coincident Barnes-Hut
  nodes separate deterministically (16.4x faster at `N = 4,000`); `convex_hull`
  hoists scratch buffers; `gpui-pretext` keeps active breaks sorted for
  short-tail early exit; untrusted-input caps guard density grids, scanlines,
  contours, layout expressions, LaTeX math, Mermaid, and file parsers.
- **CLI decoupling and QA gates**: `gpui-toolkit-cli` decoupled from native
  windowing/GPU shader toolchains via optional `app` features on `gpui-themes`
  and `gpui-component-lab`; `.debug_selector` instrumentation and 150 active
  `.expect(...)` `debug_bounds` checks enabled across UI and audio tests;
  rope proptests, parser fuzz targets, `cargo deny`, and `gpui-toolkit doctor`
  wired into CI.

## Upgrading from 0.10

- **Version bump**: update internal and consumer `gpui-*` crate requirements
  from `"0.10"` to `"0.11"` (all 39 crates and Python metadata are synchronized
  at `0.11.8`).
- **MSRV increase**: minimum supported Rust version increased from `1.89` to
  `1.100`, declared workspace-wide and enforced in CI.
- **Retained-frame rendering**: views that read untracked state
  (interior-mutable cells, wall-clock time) must call `cx.notify()` when that
  state changes; set `GPUI_VIEW_RETENTION=0` to revert to the previous drawing
  model while migrating.
- **Foreign-parent FFI**: the borrowed-pointer `EditorRegistry` was removed in
  favor of token-owned registry handles, and C ABI flag parameters now use `u8`
  rather than Rust `bool`.
- **Packaging lanes**: crates.io wave 1 is aligned to `gpui-layout-expr` and
  `gpui-profiler` (`publish = false` outside wave 1); `gpui-ui-kit-macros` and
  `gpui-design` are deferred until their registry predecessors are published.
