# Retained IR, session protocol, and Python API contracts: Partition 007

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Partition:** `007-python-runtime`

## Language-neutral UI IR and host-view contract (`ui_ir.rs`, `host_view.rs`) { #ui-ir-and-host-view }

`crates/gpui-python-runtime` exports a renderer-independent retained Intermediate Representation ([IR](#glossary-ir)) under `default = []` and a reusable GPU-accelerated User Interface ([GPUI](#glossary-gpui)) host entity under `feature = "host-view"` (introduced in commit `4eb7665a`). Non-Python language wrappers (such as Elisp hosts) embed `PythonIrShowcase` directly in-process without spawning a Python subprocess.

```rust
pub const PYTHON_APP_IR_SCHEMA_VERSION: u32 = 1;
// Structural validation caps enforced inside UiNode::validate:
// MAX_UI_NODE_DEPTH = 64, MAX_UI_NODES = 10_000

pub struct PythonAppIr {
    pub schema_version: u32,
    pub title: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub sidebar_title: String,
    pub sidebar_subtitle: String,
    pub miniapp: Option<MiniAppShellConfig>,
    pub serial_reducer: bool,
    pub tick_interval: Option<f64>,
    pub sections: Vec<UiSection>,
}

impl PythonAppIr {
    pub fn validate(&self) -> Result<(), UiIrError>;
    pub fn apply_patch_ops(&mut self, ops: &[PatchOp]) -> Result<(), UiIrError>;
    pub fn apply_patch_ops_to_value(tree: &mut Value, ops: &[PatchOp]) -> Result<(), UiIrError>;
    pub fn from_patched_value(tree: &Value) -> Result<Self, UiIrError>;
}

pub struct CustomSlotNode {
    pub id: String,
    pub slot_kind: String,
    pub props: serde_json::Map<String, Value>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

// Feature-gated under `host-view`:
pub type CustomSlotRenderer = Rc<
    dyn Fn(&CustomSlotNode, &Theme, &DesignSystem, &mut Context<PythonIrShowcase>) -> AnyElement,
>;

pub fn new_in_process_session(
    on_host_message: impl Fn(HostMessage) + Send + Sync + 'static,
) -> (PythonSession, InProcessHostHandle);

impl InProcessHostHandle {
    pub fn send(&self, message: PythonMessage) -> Result<(), String>;
}

impl PythonIrShowcase {
    pub fn new_ready(cx: &mut Context<Self>, presentation: PresentationStore, app: PythonAppIr, session: PythonSession) -> Self;
    pub fn new_in_process_empty(cx: &mut Context<Self>, session: PythonSession) -> Self;
    pub fn new_in_process(cx: &mut Context<Self>, app: PythonAppIr, session: PythonSession) -> Self;
    pub fn set_custom_slot_renderer(&mut self, renderer: Option<CustomSlotRenderer>);
    pub fn set_chromeless_embedded(&mut self, chromeless: bool);
    pub fn set_current_section(&mut self, section_id: impl Into<String>);
    pub fn current_section(&self) -> &str;
    pub fn app_ir(&self) -> Option<&PythonAppIr>;
    pub fn load_error(&self) -> Option<&str>;
    pub fn clear_load_error(&mut self);
    pub fn apply_direct_message(&mut self, message: PythonMessage);
}
```

`UiNode` is a serde-tagged enum (`#[serde(tag = "kind", rename_all = "snake_case")]`) comprising 83 variants across layout (`Vstack`, `Hstack`, `Wrap`, `Grid`, `Center`, `AspectRatio`, `Resizable`, `Divider`, `Spacer`, `AppShell`, `TopNav`, `MobileNav`, `Layer`, `VisuallyHidden`), text and display (`Heading`, `Text`, `Code`, `SectionHeader`, `Card`, `Badge`, `Metric`, `Progress`, `Spinner`, `ThinkingOrb`, `Breadcrumbs`, `Alert`, `Toast`, `Tooltip`, `EmptyState`, `Markdown`, `Blockquote`, `Carousel`, `SelectableCard`, `Citation`, `Timestamp`, `MetadataList`, `Skeleton`, `Lightbox`, `HoverCard`, `Calendar`, `Pagination`, `List`, `Chat`), overlays and navigation (`Dialog`, `ConfirmDialog`, `Menu`, `MenuBar`, `ContextMenu`, `Popover`, `Tabs`, `Stepper`, `Accordion`), forms and editors (`Form`, `Button`, `TextInput`, `NumberInput`, `Slider`, `Select`, `ColorPicker`, `PathInput`, `Checkbox`, `Toggle`, `DateRangeInput`, `TimeInput`, `DateTimeInput`, `FileInput`, `Tokenizer`, `Field`, `FieldStatus`, `ListEditor`), tables and charts (`Table`, `TableV2`, `PxChartV2`), audio controls (`AudioPotentiometer`, `AudioVerticalSlider`, `AudioVolumeKnob`, `AudioHorizontalMeter`, `AudioLevelMeter`, `AudioSpectrum`), 2D/3D scenes (`Scene2D`, `Scene3d`, `MeshPlot`), and embedding slots (`CustomSlot`).

## Session control plane contract (`session.rs`) { #session-protocol }

Host and guest peers exchange newline-delimited JSON messages (`PYTHON_APP_SESSION_VERSION = 1`, `DEFAULT_MAX_SESSION_MESSAGE_BYTES = 4 MiB`) tagged by `"type"`. Binary frames emit a JSON header line followed immediately by `byte_length` raw payload bytes and a framing newline.

```rust
pub const PYTHON_APP_SESSION_VERSION: u32 = 1;
pub const DEFAULT_MAX_SESSION_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_HOST_CAPABILITIES: &[&str] = &[ /* 26 symbolic capabilities */ ];

pub enum HostMessage {
    Initialize(Initialize),
    Event(UiEvent),
    Cancel { request_id: String },
    Shutdown(Shutdown),
    Heartbeat { id: String },
    EffectResult { request_id: String, result: Value },
    CommandResult { request_id: String, result: Value },
    ResourceFrameResult { resource_id: String, generation: u64, sequence: u32, byte_length: usize, complete: bool, accepted: bool, error: Option<String> },
    MeshFrameResult { resource_id: String, generation: u64, sequence: u32, byte_length: usize, complete: bool, accepted: bool, error: Option<String> },
    ProfilerSample { subscription_id: String, sequence: u64, sample: Value },
}

pub enum PythonMessage {
    Ready(SessionReady),
    Snapshot { app_ir: PythonAppIr },
    Patch(Patch),
    Job(JobUpdate),
    JobLog(JobLog),
    ResourceFrame(AudioFrame),
    DatasetFrame(DatasetFrame),
    MappedDatasetFrame(MappedDatasetFrame),
    MeshFrame(MeshFrame),
    ResourceDescriptor(ResourceDescriptor),
    DropResource { resource_id: String, generation: u64 },
    Effect { request_id: String, effect: String, arguments: Value },
    Command { request_id: String, command: String, arguments: Value },
    Acknowledged { request_id: String },
    Rejected(ProtocolError),
    Superseded(ActionSuperseded),
    Error(ProtocolError),
    Heartbeat { id: String },
    TickSchedule { interval: Option<f64> },
}

pub fn parse_python_message(line: &[u8], max_bytes: usize) -> Result<PythonMessage, SessionError>;
```

`PatchOp` defines 16 atomic operations: `Set`, `Insert`, `Remove`, `Replace`, `Reorder`, `ReplaceMeshGeometry`, `ReplaceMeshField`, `SetMeshPlotProp`, `SetMeshPlotSelection`, `ClearMeshPlotSelection`, `SetMeshPlotCamera`, `ResetMeshPlotCamera`, `SetMeshPlotViewport`, `ResetMeshPlotViewport`, `Scene2DReplace` (`scene2d_replace`), and `Scene2DPatch` (`scene2d_patch`). `SessionState` enforces strictly increasing patch revisions, non-decreasing per-plot mesh generations, non-decreasing resource generations with immutable per-generation schema fingerprints, and idempotent `JobState` transitions (`Queued`, `Running`, `Cancelling`, `Cancelled`, `Succeeded`, `Failed`).

## Binary data plane and retained scene contracts { #binary-and-scenes }

All binary frame payloads stay outside JSON control snapshots and enforce explicit byte budgets, deterministic eviction, and 64-bit Fowler-Noll-Vo 1a ([FNV-1a](#glossary-fnv1a)) integrity checks (except real-time audio frames, which coalesce by `(generation, sequence)` and drop non-finite samples). Exact limits and schema versions appear in [Annex A](#annex-a-limits-and-schemas).

- **Dataset and dense-array frames (`dataset_frames.rs`):** Transports Apache Arrow Inter-Process Communication ([IPC](#glossary-ipc)) streams or dense little-endian numeric arrays (`f64`, `f32`, `i64`, `i32`, `i16`, `i8`, `u64`, `u32`, `u16`, `u8`, `bool`). Desktop hosts negotiate `resource_mmap_frames` and map `0600` files via `MappedDatasetPayload::map_file` (`O_CLOEXEC | O_NOFOLLOW`), unlinking on Unix immediately after mapping. `DatasetFrameStore` executes projection, typed `DatasetFilter` Abstract Syntax Tree ([AST](#glossary-ast)) predicates, `group_by` aggregation (`count`, `sum`, `mean`, `min`, `max`, `first`, `last`), sorting, and bounded Level of Detail ([LOD](#glossary-lod)) chart sampling (`MAX_DATASET_CHART_POINTS = 4,096`).
- **Mesh frames and `MeshPlot` (`mesh_frames.rs`, `meshplot.rs`, `native_mesh_plot.rs`):** Reassembles chunked little-endian frames (`Geometry`, `Field`, `Mask`, `Ids`) under reference-counted First In, First Out ([FIFO](#glossary-fifo)) eviction and caches decoded `Arc` slices plus up to 64 `TriangleMesh`/`ScalarField` instances. `MeshPlotSpec` (`schema_version = 1`) validates views (`planar`, `axisymmetric_section`, `axisymmetric_revolve`, `surface3d`), modes (`mesh`, `scalar_fill`, `filled_contours`, `isolines`, `fill_and_isolines`), color scales, ranges, missing-value policies (`reject`, `mask_nan`), responsive sizing, axes, contour levels, toolbar actions, and colorbars.
- **Scene2D and Scene3D (`scene2d.rs`, `scene3d/`, `spec_cache.rs`, `cache.rs`, `gpui_adapter.rs`):** `Scene2DScene` (`version = 1`) supports `Group`, `Rect`, `RoundedRect`, `Circle`, `Line`, `Path`, and single-line `Text` nodes, solid and linear-gradient brushes, clips, shadows, transforms, target-property transitions, `GridSpec` hit testing, and 5 `Scene2DInput` variants (`Pointer`, `Key`, `Activate`, `Lifecycle`, `TransitionComplete`). `TypedSpecCache` (`SCENE3D_SPEC_SCHEMA_VERSION = 1`, Least Recently Used ([LRU](#glossary-lru)) default capacity `128`) and `RetainedSceneCache` split geometry/material fingerprints from camera/interaction fingerprints so `Gpui3DCache` updates orbit cameras without re-parsing geometry.
- **Scientific mesh filter bridge (`mesh_api.rs`):** Exposes 10 JSON request functions (`mesh_filters`, `mesh_problem`, `mesh_streamlines`, `mesh_geometry`, `mesh_particles`, `mesh_statistics`, `mesh_ftle`, `mesh_read`, `mesh_write`, `mesh_read_pvd`) bridging `gpui-mesh` and `gpui-dataset-transformation` across 33 filter ops (including batched `cell_to_point` via `CellToPointPlan`), Finite-Time Lyapunov Exponent ([FTLE](#glossary-ftle)) computation, and base64 `vtu`/`vtu-zlib`/`obj`/`ply`/`stl`/ParaView Data ([PVD](#glossary-pvd)) serialization.

## PyO3 native extension and Python package contract { #python-and-pyo3 }

`pyproject.toml` builds the `gpui-toolkit` (`0.12.0`) wheel via `maturin` (`>=1.9,<2`) with `bindings = "pyo3"`, `features = ["python-extension"]`, `requires-python = ">=3.10"`, zero mandatory runtime dependencies, and optional extra `arrow = ["pyarrow>=14"]`.

- **Private extension (`gpui_toolkit._native`, `python_extension.rs`):** Compiles with `pyo3 = "0.30.1"` (`abi3-py310`), exporting 326 functions and 28 classes across `gpui-d3rs` (arrays, statistics, sorting, ticks, scales, color spaces, interpolation, shapes, contours, density, Delaunay, force, hierarchy, chord, geo/versor/TopoJSON, Delimiter-Separated Values ([DSV](#glossary-dsv)) fetch, hexbin, tile, sankey, axis/grid/legend layout, time, timer, transition, easing, drag/brush/zoom, quadtree, LOD pyramid, random number generators), `gpui-px` (color scales, ranges, keyboard action mapping, capability report, treemap layout, 2D mesh picking), `mesh_api` (10 mesh functions), `dataset_arrow_ipc`, and `fnv1a_64` (releases the Global Interpreter Lock ([GIL](#glossary-gil)) above 64 KiB).
- **Python package (`python/gpui_toolkit/`):** Ships 37 `.py` modules, `py.typed`, and 7 `.pyi` stub files (`charts`, `data`, `events`, `game_audio`, `native`, `px`, `scene2d`). Top-level exports in `__init__.py` include `App`, `Section`, `section`, `SessionContext`, `Event`, `CancellationToken`, `State`, `Binding`, `Computed`, `StateStore`, `ValidationResult`, `application_data_dir`, `Scene2D` / `Scene2DPatch` primitives and input events, `GameCueAdapter` / `CueBackend`, `Capability` / `capabilities`, `UnsupportedCapability`, and 30 `__all__` submodules.
- **Environment and local automation contract:** `GPUI_TOOLKIT_DUMP_IR=1` prints `App.to_spec()` JSON without launching a window, `GPUI_TOOLKIT_SESSION=1` enters `App.serve()` over stdio, `GPUI_TOOLKIT_EMBEDDED_SESSION=1` enters `App.serve()` without exec-ing a host binary, `GPUI_TOOLKIT_VALIDATE_ONLY=1` validates via the host binary and exits, `GPUI_TOOLKIT_HOST` / `GPUI_PYTHON` override binary discovery, `GPUI_TOOLKIT_DATA_DIR` overrides persistent storage, and `GPUI_TOOLKIT_DEV_API=<dir>` enables the opt-in `request.json`/`response.json` file mailbox (`64 KiB` max request, 25 ms poll, commands `status`, `select`, `click`, `pointer`, `key`, `window_click`).

## Embedded CPython and mobile host contract { #embedded-and-mobile }

`embedded.rs` (`feature = "embedded"`, Unix) and the mobile host crates (`gpui-python-mobile-ios`, `gpui-python-mobile-android`) run CPython 3.15.2 in-process on a dedicated thread connected to `PythonSession` via two OS pipes (`std::io::pipe()`), reusing the exact session-v1 protocol without negotiating `resource_mmap_frames`.

```rust
// crates/gpui-python-runtime/src/embedded.rs
pub fn spawn_embedded_session(
    script: &Path,
    python_paths: &[PathBuf],
) -> Result<EmbeddedSession, EmbeddedError>;

impl EmbeddedSession {
    pub fn send(&mut self, message: &HostMessage) -> Result<(), EmbeddedError>;
    pub fn shutdown(self, reason: &str) -> Result<(), EmbeddedError>;
    pub fn into_transport(self) -> (BufReader<PipeReader>, std::io::PipeWriter, EmbeddedThread);
}

// crates/gpui-python-runtime/mobile/ios/src/lib.rs (staticlib + cdylib)
#[unsafe(no_mangle)]
pub extern "C" fn python_mobile_ios_start();

// crates/gpui-python-runtime/mobile/android/src/lib.rs (cdylib)
#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp);
```

- **iOS bundle contract (`mobile/ios/`):** `python_mobile_ios_start` wraps startup in `ffi_guard` (`catch_unwind`), sets `PYTHONHOME=<bundle>/python` and `PYTHONDONTWRITEBYTECODE=1` before thread creation, links `Python.xcframework` via `build.rs`, and registers `showcase::run_embedded_app` with `gpui_ios::ios::ffi`.
- **Android bundle contract (`mobile/android/`):** `android_main` installs `gpui_android::android::jni::install_panic_hook()`, verifies `assets/gpui_bundle_manifest.txt` via `validate_manifest_rel_path` (rejecting empty, NUL, backslash, `.`, `..`, and rooted paths), purges stale `app/` and `python/` directories when the FNV-1a `.gpui_bundle_hash` marker changes, initializes `PYTHONHOME`, `PYTHONDONTWRITEBYTECODE=1`, and `GPUI_TOOLKIT_DATA_DIR` once via `Once`, and invokes `gpui_android::run_android_app`. Recreated activities reattach to `PARKED_EMBEDDED_SESSION` by sending a second `initialize` handshake.

---

## Annex A: Wire protocol versions, limits, and capability registry { #annex-a-limits-and-schemas }

| Subsystem / constant | Value | Enforcement location |
| :--- | :--- | :--- |
| `PYTHON_APP_IR_SCHEMA_VERSION` | `1` | `src/ui_ir.rs` (`PythonAppIr::validate`) |
| `MAX_UI_NODE_DEPTH` / `MAX_UI_NODES` | `64` / `10,000` | `src/ui_ir.rs` (`UiNode::validate`) |
| `PYTHON_APP_SESSION_VERSION` | `1` | `src/session.rs` (`SessionState::validate_ready`) |
| `DEFAULT_MAX_SESSION_MESSAGE_BYTES` | `4 MiB` (`4,194,304`) | `src/session.rs` (`parse_python_message`) |
| `ResourceDescriptor::schema_version` | `2` | `src/session.rs` (`ResourceDescriptor::validate`) |
| `MAX_OUTBOUND_MESSAGES` / `MAX_OUTBOUND_BYTES` | `128` / `2 MiB` | `bin/showcase/python.rs` (`PythonOutboundWriter`) |
| `MAX_INBOUND_MESSAGES` / `MAX_INBOUND_BYTES` | `256` / `32 MiB` | `bin/showcase/python.rs` (`InboundBudget`) |
| `MAX_STDERR_LINES` / `MAX_STDERR_LINE_BYTES` / `MAX_STDERR_BYTES` | `1,000` / `8 KiB` / `256 KiB` | `bin/showcase/python.rs` (`StderrLog`) |
| `MAX_DATASET_FRAME_BYTES` / `MAX_DATASET_STORE_BYTES` | `16 MiB` (chunked `DatasetFrame`) / `1 GiB` (store and `MappedDatasetFrame` header cap) | `src/dataset_frames.rs` |
| `MAX_DATASET_PREVIEW_ROWS` / `MAX_DATASET_CHART_POINTS` | `512` / `4,096` | `src/dataset_frames.rs` |
| `MAX_MESH_FRAME_BYTES` / `MAX_MESH_RESOURCE_BYTES` / `MAX_MESH_CHUNKS` | `16 MiB` / `1 GiB` / `1,048,576` | `src/mesh_frames.rs` |
| `MESHPLOT_SPEC_SCHEMA_VERSION` | `1` | `src/meshplot.rs` |
| `MAX_AUDIO_FRAME_BYTES` / `MAX_AUDIO_STREAMS` | `256 KiB` / `64` | `src/audio_stream.rs` |
| `MAX_METER_CHANNELS` / `MAX_SPECTRUM_BINS` | `128` / `32,768` | `src/audio_stream.rs` |
| `SCENE2D_SCHEMA_VERSION` | `1` | `src/scene2d.rs` |
| `Scene2D` caps (`MAX_NODES`, `MAX_PATH_COMMANDS`, `MAX_GRID_CELLS`, `MAX_GROUP_DEPTH`, `MAX_TEXT_BYTES`, `MAX_ID_BYTES`, `MAX_DIMENSION`) | `65,536`, `65,536`, `1,000,000`, `64`, `1 MiB`, `256`, `1,000,000.0` | `src/scene2d.rs` (`Scene2DScene::validate`) |
| `SCENE3D_SPEC_SCHEMA_VERSION` / `DEFAULT_TYPED_SPEC_CACHE_MAX_ENTRIES` | `1` / `128` | `src/spec_cache.rs` |
| `SurfaceSpec` static `AXIS_RAMP_MAX` | `65,536` (`512 KiB`) | `src/scene3d/surface_spec.rs` |
| `GPUI_TOOLKIT_DEV_API` `MAX_REQUEST_BYTES` / `POLL_INTERVAL` | `64 KiB` / `25 ms` | `bin/showcase/dev_api.rs` |

## Annex B: `python-surface.toml` parity summary at `HEAD` (`3a6f15ee`) { #annex-b-surface-manifest }

| Manifest section | Entry count | Breakdown / current status |
| :--- | :---: | :--- |
| `surface` metadata | 1 | `schema_version = 1`, `aggregate_crate = "gpui-toolkit"`, `aggregate_feature = "all"`, `rustdoc_packages = ["gpui-d3rs", "gpui-px"]`, `release_ready = false` |
| `inventory.crate` | 32 | First-party crates tracked; 8 crates currently lack capability dispositions (`gpui-dataset-transformation`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-mesh`, `gpui-scene3d`, `gpui-web-foreign`, `gpui-win-foreign`) |
| `capability` | 522 | `direct: 414`, `declarative: 47`, `host-owned: 25`, `command: 19`, `non-consumer: 10`, `platform-unavailable: 3`, `event: 2`, `opaque: 2` |
| `requirement` | 21 | All 21 design-level requirement links resolve to valid capability IDs |
| `rustdoc_completion_scope` | 68 | Priority module scopes across `gpui-d3rs` and `gpui-px` |
| `rustdoc_classification` | 2,235 | `translated: 1,611`, `direct: 555`, `host-owned: 69` (against `12,678` frozen symbols in `python-rustdoc-inventory.json`: `10,260` in `gpui-d3rs 0.9.19` + `2,418` in `gpui-px 0.9.14`) |
| `rustdoc_classification_rule` | 1 | `gpui-d3rs.examples` -> `intentionally-excluded` |
| `symbol` | 57 | `translated: 35`, `host-owned: 14`, `direct: 8` |

## Annex C: Cargo features in `gpui-python-runtime` { #annex-c-cargo-features }

| Feature | Purpose and key dependencies |
| :--- | :--- |
| `default` | Empty (`[]`); GPUI-free IR, session, binary frame stores, Scene2D/Scene3D/MeshPlot specs, and `mesh_api` |
| `gpui` | Adds `gpui`, `gpui-d3rs` (`gpu-3d`), and `glam`, enabling `gpui_adapter::Gpui3DCache` |
| `host-view` | Adds `gpui` plus `gpui-ui-kit`, `gpui-audio-kit`, `gpui-px`, `gpui-design`, `gpui-themes`, `gpui-builder`, `gpui-pretext`, `gpui-profiler`, `gpui-scaffolder`, `gpui-scene3d`, `gpu-2d`, `gpu-3d`, `gpu-metal`; enables `host_view`, `showcase`, and `native_mesh_plot` |
| `showcase` | Adds `gpui-miniapp` on top of `host-view`; required by `gpui-python-showcase` and `gpui-python-host` binaries |
| `python-extension` | Enables `_python-extension` (`pyo3`, `gpui-d3rs`, `gpui-px`) plus `pyo3/extension-module` for maturin `cdylib` wheels |
| `_python-extension` | Internal test feature enabling `python_extension.rs` without `pyo3/extension-module` so `cargo test --features embedded,_python-extension` links `libpython` |
| `embedded` | Enables `pyo3/auto-initialize` and `embedded::spawn_embedded_session` (Unix) for in-process CPython hosts |
| `alloc-profiling` | Enables `gpui-profiler/global-allocator` for allocation contract testing |
| `perf-test` | Enables `showcase`, `alloc-profiling`, `gpui/test-support`, and `gpui_wgpu` |
| `native-qa` | Enables `showcase` plus `gpui_macos` test support for macOS native QA |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ast"></a>**AST** | Abstract Syntax Tree used by `DatasetFilter` to evaluate column predicates inside `DatasetFrameStore`. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-dsv"></a>**DSV** | Delimiter-Separated Values parser and formatter exposed from `gpui-d3rs::fetch` via `gpui_toolkit._native`. | [PyO3 native extension and Python package contract](#python-and-pyo3) |
| <a id="glossary-fifo"></a>**FIFO** | First In, First Out eviction ordering used by `MeshFrameStore` for unreferenced mesh resources. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-fnv1a"></a>**FNV-1a** | Fowler-Noll-Vo 1a 64-bit checksum verifying binary dataset frames, mesh frames, and Android bundle manifests. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-ftle"></a>**FTLE** | Finite-Time Lyapunov Exponent computed over a mesh time series by `mesh_api::mesh_ftle`. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-gil"></a>**GIL** | Global Interpreter Lock in CPython, released during heavy native operations in `gpui_toolkit._native`. | [PyO3 native extension and Python package contract](#python-and-pyo3) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework owned on the Rust side of the host-view boundary. | [Language-neutral UI IR and host-view contract (`ui_ir.rs`, `host_view.rs`)](#ui-ir-and-host-view) |
| <a id="glossary-ipc"></a>**IPC** | Inter-Process Communication, referring to Apache Arrow IPC stream serialization for `Dataset` resources. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI and scene schemas exchanged with `gpui-python-runtime`. | [Language-neutral UI IR and host-view contract (`ui_ir.rs`, `host_view.rs`)](#ui-ir-and-host-view) |
| <a id="glossary-lod"></a>**LOD** | Level of Detail downsampling executed in `DatasetFrameStore` for bounded chart rendering. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-lru"></a>**LRU** | Least Recently Used eviction policy applied by `TypedSpecCache`. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
| <a id="glossary-pvd"></a>**PVD** | ParaView Data XML collection format linking per-timestep mesh parts, loaded by `mesh_api::mesh_read_pvd`. | [Binary data plane and retained scene contracts](#binary-and-scenes) |
