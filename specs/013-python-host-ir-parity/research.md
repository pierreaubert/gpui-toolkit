# Phase 0 research: Standalone Python host, incremental IR patching, and parity manifest

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `013-python-host-ir-parity`
* **Specification:** `specs/013-python-host-ir-parity/spec.md`

## Desktop host and showcase chrome decoupling { #research-host-chrome }

Inspecting `crates/gpui-python-runtime/bin/host.rs`, `bin/showcase.rs`, `src/host_view.rs`, `bin/showcase/python.rs`, and `bin/showcase/python_ir_showcase.rs` shows three coupled mechanisms:

1. `bin/host.rs` embeds `bin/showcase.rs` (`#[path = "showcase.rs"]`) and calls `host_view::main()`. `host_view::main()` always constructs `PresentationStore::open()`, calls `python::load_python_session_blocking()` (which defaults to `CARGO_MANIFEST_DIR/python/showcase.py` when `argv[1]` is absent), and opens `PythonIrShowcase::new_ready` with `chromeless_embedded = false`.
2. `PythonIrShowcase::render` (`python_ir_showcase.rs:19793`) branches on `self.chromeless_embedded`:
   - When `true` (used by `new_in_process` / `new_in_process_empty`), it omits the sidebar and `"Simulation jobs"` footer panel, and also skips `start_dev_api`, `observe_presentation`, `observe_window_activation`, `observe_window_close`, `apply_miniapp_shell`, `observe_miniapp_shell_state`, and `schedule_qa_pointer_event`.
   - When `false`, it always renders `render_sidebar` (or `render_compact_section_navigation` below 700 px) and `render_job_panel` (`"Simulation jobs"`).
3. `App.to_spec()` (`app.py:124`) and `PythonAppIr::validate()` (`ui_ir.rs:155`) require non-empty `sections` and provide no single-page `root` or `chrome` declaration.

Decision: Replace the boolean `chromeless_embedded` split with a 3-mode `HostChromeMode` (`Showcase`, `StandaloneHost`, `ChromelessEmbedded`), plus an optional `chrome: Option<ChromeMode>` (`auto` / `none` / `sidebar`) on `PythonAppIr` (`#[serde(default)]`) and `App(root=..., chrome=...)`. `bin/host.rs` invokes `host_view::main_host()` (`HostChromeMode::StandaloneHost`), which requires an explicit script or `--gpui-serve` flag, uses `PresentationStore::in_memory()` by default (or scoped by `GPUI_TOOLKIT_APP_ID` / `miniapp.app_name` when `GPUI_TOOLKIT_DATA_DIR` or `GPUI_TOOLKIT_APP_ID` is set), keeps `dev_api` and `MiniAppConfig` window lifecycle hooks active, omits the `"Python UI"` sidebar and `"Simulation jobs"` footer card for single-section or `chrome = "none"` apps (and sets `desktop_sidebar_reserve`, `navigation_reserve`, and `section_heading_reserve` to `0.0` so `Scene2D` uses the full viewport), and keeps `"Simulation jobs"` off in `StandaloneHost` even for multi-section apps. Mobile `run_embedded_app` (`host_view.rs:146`) also follows `StandaloneHost` chrome rules while preserving mobile globals. `bin/showcase.rs` preserves `HostChromeMode::Showcase`.

## Persistent `asyncio` loop and `App.run()` bootstrap { #research-asyncio-exec }

Inspecting `crates/gpui-python-runtime/python/gpui_toolkit/app.py` and `bin/showcase/python.rs` reveals four baseline defects:

1. `_run_awaitable` (`app.py:55-64`) calls `asyncio.run(_await_outcome(awaitable))` on every `on_session_ready`, `on_action`, `on_scene2d_event`, `on_tick`, `on_session_shutdown`, `on_effect_result`, `on_command_result`, and `on_profiler_sample` call. Each invocation creates and destroys an event loop, breaking persistent `asyncio.Task` background coroutines, queues, locks, and sockets across events.
2. `App.run()` (`app.py:176`) calls `os.execv(host, [host, str(Path(sys.argv[0]).resolve())])`. This drops `sys.argv[1:]`, replaces the running Python process, re-executes top-level module code when `gpui-python-host` spawns a second Python child, and prevents `App.run()` from returning to the caller on window close.
3. `python_path(script)` (`bin/showcase/python.rs:1638`) unconditionally prepends `PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("python")` ahead of `script.parent()` and `PYTHONPATH`, shadowing installed wheels in dev environments and injecting a build-host path on user machines.
4. `python_executable()` (`bin/showcase/python.rs:1625`) checks `GPUI_PYTHON` and `repo_root()/venv/bin/python`, missing `VIRTUAL_ENV` and `.venv/bin/python`.

Decision:

- Start one persistent `asyncio` event loop on a dedicated background thread (`gpui-asyncio-loop`) inside `App.serve()`. Because `SessionContext._publication_lock` is a thread-owned `threading.RLock`, `gpui-reducer` / `gpui-action` workers never hold `_publication_lock` across `asyncio.run_coroutine_threadsafe(_await_outcome(awaitable), loop).result()` or across `await` (avoiding cross-thread deadlocks when an `async def` handler calls `context.patch()` or `context.send()` on `gpui-asyncio-loop`), while `ThreadPoolExecutor(max_workers=1)` preserves sequential execution order for `serial_reducer=True` and `scene2d.tick` completion acknowledgements. On `"shutdown"` or `input_stream` EOF, run `on_session_shutdown`, join `ThreadPoolExecutor` workers (`executor.shutdown(wait=True, cancel_futures=True)`), then cancel pending loop tasks with a bounded timeout, shut down async generators, stop and close the loop, and join `gpui-asyncio-loop`. Keep `asyncio.run(...)` fallback in `_run_awaitable` when called outside `App.serve()`.
- In `App.run()`, launch `subprocess.Popen([host, "--gpui-serve"], stdin=PIPE, stdout=PIPE)` and invoke `self.serve(input_stream=proc.stdout, output_stream=proc.stdin)` in the existing Python process (waiting on `proc` with a bounded timeout and calling `terminate()` / `kill()` on hang or error). This keeps `sys.argv[1:]` and module state untouched without `os.execv`. On `stdin` EOF in `--gpui-serve` mode, `gpui-python-host` exits via `cx.quit()` rather than showing a `"Restart Python application"` button, `GPUI_TOOLKIT_VALIDATE_ONLY` never writes prose to `stdout` when `--gpui-serve` is active, and `main_host()` flushes `HostMessage::Shutdown` + cleans up `TempDir` synchronously before returning (no detached `"gpui-python-reaper"` race). Add optional `#[serde(default)] resource_directory` and `resource_token` fields to `HostMessage::Initialize` (`session.rs`) read in `SessionContext.__init__` before falling back to `GPUI_TOOLKIT_RESOURCE_DIR` / `GPUI_TOOLKIT_RESOURCE_TOKEN`. Keep an `os.execv(host, [host, script, *sys.argv[1:]])` fallback when `GPUI_TOOLKIT_EXEC=1` or `_host_binary()` resolves a non-`--gpui-serve` binary (`gpui-python-showcase`).
- When `gpui-python-host <script> [args...]` runs directly (such as `scripts/python_games_smoke.py`), parse `<script>` and forward trailing `[args...]` (stripping a single optional `--` separator if present) to `python_executable()`, resolve `VIRTUAL_ENV` and `.venv` before `venv`, and in `StandaloneHost` place `script.parent()` and existing `PYTHONPATH` ahead of `CARGO_MANIFEST_DIR/python` (appending `CARGO_MANIFEST_DIR/python` only if `.is_dir()`).

## Incremental IR patching and surgical `TableRows` invalidation { #research-incremental-ir }

Inspecting `PythonIrShowcase::apply_patch_message` (`python_ir_showcase.rs:19191-19306`) and `PythonAppIr::apply_patch_ops` (`ui_ir.rs:202-235`) shows that every patch currently clones `self.app_value` (`Value`), runs JSON tree walks 5+ times, deserializes the full `PythonAppIr` via `PythonAppIr::from_patched_value`, re-validates every node in every section, and calls `self.table_rows.clear()` unconditionally inside `commit_app`.

Decision:

- Implement direct in-place typed patching on `PythonAppIr` (`apply_patch_ops_incremental(&mut self, ops: &[PatchOp]) -> Result<IncrementalPatchReport, UiIrError>`) backed by a transaction-wide live ID/node-count tracker (`Remove("x") + Insert("x")` succeeds, `Insert("x") + Insert("x")` fails) and an explicit per-op `PatchUndo` vector.
  - `PatchOp::Set`: locate the target `&mut UiNode` directly, serialize only that single node (temporarily taking any child `Vec`/`Box` slots if needed so container `Set` is also `O(1)`), check `object.contains_key(property)`, validate `"id"` uniqueness when `property == "id"`, validate nested subtrees and collect removed descendant table IDs when `property` is child-bearing (`"children"`, `"content"`, `"footer"`, `"header"`, `"sidebar"`, `"child"`, `"trigger"`, `"action"`, `"items"`), deserialize and validate that node at its tree depth, and record the previous node state for undo.
  - `PatchOp::Replace` / `Insert` / `Remove` / `Reorder`: deserialize and validate only the inserted/replacement `UiNode` subtree, check incremental ID uniqueness (against live IDs updated across earlier ops in the same transaction) and `MAX_UI_NODE_DEPTH` / `MAX_UI_NODES`, collect descendant `Table` IDs from `Remove`d/`Replace`d subtrees, mutate only the parent's child slot, and record exact restore undo entries.
  - `PatchOp::Scene2DReplace` / `Scene2DPatch`: validate and mutate `UiNode::Scene2D.scene` directly in Rust (`Scene2DCache` / in-place patch), storing only the prior `Scene2DScene` (or inverse) in the undo stack without JSON round-tripping the scene.
  - `PatchOp::{ReplaceMeshGeometry, ReplaceMeshField, SetMeshPlotProp, ...}`: mutate only `UiNode::MeshPlot.spec`, validate only that `MeshPlotSpec`, and record the prior `spec` value for undo.
- If `validate_mesh_plot_resources_in_ir` or `sync_mesh_plot_resource_refs` fails after applying `ops`, invoke `undo.rollback(&mut app)` in reverse order so `self.app` stays unchanged.
- Replace `Value` tree walks (`validate_mesh_plot_resources`, `collect_mesh_plot_resource_refs`, `mesh_plot_ids`, `px_chart_ids`, `collect_scene2d_ids`, `scene2d_surface_ids_in_section`, `mesh_plot_spec_id_for_node`, `dev_api.rs`, and `record_mesh_resource_error`) with direct `&PythonAppIr` traversals (`start_dev_api` initializes on first `render()` after `apply_snapshot_message`, and `Command::Status` serializes `&self.app` on demand when `self.app_value` is `None`).
- Materialize `self.app_value` only under `#[cfg(test)]` (or when pre-populated), updating it surgically in place via `apply_patch_op` only AFTER typed, resource, and `sync_mesh_plot_resource_refs` validations succeed (normalizing only single `Insert`/`Replace` nodes rather than re-serializing the whole `PythonAppIr`).
- Key `self.table_rows` by `(TableCacheKey, usize, usize)` where `TableCacheKey::Id(String)` keys named tables and `TableCacheKey::AnonPtr(*const TableNode)` keys anonymous tables, invalidating only touched `TableCacheKey::Id` entries (including descendant tables inside `Remove`d/`Replace`d/child-`Set` subtrees) plus `TableCacheKey::AnonPtr` entries inside structurally reallocated containers instead of calling `self.table_rows.clear()`.

## `python-surface.toml` parity manifest and `gpui-px` classification { #research-surface-manifest }

Running `python3 scripts/check_python_surface.py`, `python3 scripts/check_python_v2_surface.py`, and `python3 scripts/generate_python_capabilities.py --check` established the exact baseline:

- `check_python_surface.py` reports `522 capabilities`, `32 crates`, and `8` unclassified crates: `gpui-dataset-transformation`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-mesh`, `gpui-scene3d`, `gpui-web-foreign`, `gpui-win-foreign`.
- `check_python_v2_surface.py` reports `5,576 classified, 7,102 open`: `gpui-d3rs` has `4,684` open symbols and `gpui-px` has `2,418` open symbols (`100%` of `gpui-px`'s symbols in `python-rustdoc-inventory.json`, version `0.9.14`).
- `check_python_v2_surface.py` enforces that `[[rustdoc_classification_rule]]` may use only `disposition = "intentionally-excluded"`, while `direct`, `translated`, and `host-owned` dispositions require per-symbol `[[rustdoc_classification]]` entries whose `python_path` resolves under `gpui_toolkit.<module>` (with matching `inspect.signature` parameters when `include_signature = true`) and whose `tests` exist. To satisfy `CONST-12` without coarse fake mappings, Track 3 exposes genuine Python types/functions in `gpui_toolkit.{px,accessibility,charts,meshplot}` (plus PyO3 `_native` bindings where applicable, with unit tests) for missing `gpui-px` data/helper types (`ChartError`, `ChartAnnotation*`, `ChartLegend*`, `ChartTheme`/`BarTheme`/`ScatterTheme`, `Colorbar*`, `LegendPosition`, `decimation`, `WheelConfig`/`MouseState`/`InteractionMode`, `Surface3DCamera`, `ChartCapability*`), maps host GPUI `Element`/`IntoElement` APIs to `host-owned`, and uses `[[rustdoc_classification_rule]]` (`intentionally-excluded`) only for internal/Rust-only/GPUI-render-impl modules (`visual_regression`, `qa_report`, `gpui_render`).
- `generate_python_rustdoc_inventory.py --build` invokes `cargo +nightly-2026-09-02 rustdoc -p gpui-px --lib --all-features`, which requires `MetalToolchain` on macOS. Therefore Track 3 classifies all `2,418` `gpui-px` symbols against the checked-in `python-rustdoc-inventory.json` without mutating the inventory digest.

## Buildability and baseline test probes { #research-baseline }

| Probe command | Baseline result | Blocker or detail |
| :--- | :--- | :--- |
| `cargo test -p gpui-python-runtime --lib` | PASS (`248 passed; 0 failed`) | Pure IR, session, mesh, dataset, audio, scene2d, scene3d |
| `cargo check -p gpui-python-runtime --features embedded` | PASS | Embedded CPython session compiles without warnings |
| `cargo check -p gpui-python-runtime --features showcase --target aarch64-apple-ios-sim` | PASS | Full `host_view.rs`, `python.rs`, `python_ir_showcase.rs` typecheck without `gpui_apple` |
| `cargo check -p gpui-python-runtime --features embedded,_python-extension --tests` | BLOCKED (`sotf-gpui-toolkit-gpui-apple`) | `_python-extension` pulls `gpui-px/gpui` -> `gpui-miniapp` -> `gpui_apple` (`MetalToolchain` missing locally) |
| `cargo check -p gpui-python-runtime --features showcase` | BLOCKED (`sotf-gpui-toolkit-gpui-apple`) | Host macOS `MetalToolchain` missing (`xcodebuild -downloadComponent MetalToolchain`) |
| `PYTHONPATH=crates/gpui-python-runtime/python python3 -m unittest discover -s crates/gpui-python-runtime/python/tests` | PASS (`482 tests`, `2` skipped) | Uses stdlib `unittest` (`pytest` is absent in `.venv` and system Python) |
| `python3 scripts/check_python_surface.py` | PASS (`8` unclassified crates) | Fails `--strict` due to 8 unclassified crates and `release_ready = false` |
| `python3 scripts/check_python_v2_surface.py` | PASS (`5576 classified, 7102 open`) | `2,418` open in `gpui-px`, `4,684` open in `gpui-d3rs` |
| `python3 scripts/generate_python_capabilities.py --check` | PASS | `capabilities.py` matches `python-surface.toml` |
| `PYTHONPATH=scripts python3 -m unittest discover -s scripts/tests -p 'test_python_*.py'` | PASS (`9 tests`) | Surface and rustdoc inventory script tests |

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI (`PythonAppIr`), `Scene2D`, `Scene3D`, and `MeshPlot` schemas rendered by `gpui-python-runtime`. | [Desktop host and showcase chrome decoupling](#research-host-chrome) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated build and test runners with `MetalToolchain` and nightly rustdoc installed. | [python-surface.toml parity manifest and `gpui-px` classification](#research-surface-manifest) |
