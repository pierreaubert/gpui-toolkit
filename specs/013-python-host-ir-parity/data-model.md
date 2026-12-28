# Phase 1 data model: Standalone Python host, incremental IR patching, and parity manifest

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `013-python-host-ir-parity`
* **Specification:** `specs/013-python-host-ir-parity/spec.md`

## Host chrome and single-page IR model { #chrome-model }

`PythonIrShowcase` separates window/session lifecycle from showcase navigation and job-panel chrome through two orthogonal enums:

| Type | Variants | Default | Behavior |
| :--- | :--- | :--- | :--- |
| `HostChromeMode` (Rust, `host_view` / `python_ir_showcase.rs`) | `Showcase`, `StandaloneHost`, `ChromelessEmbedded` | `Showcase` in `new_ready`, `StandaloneHost` in `main_host` and `run_embedded_app`, `ChromelessEmbedded` in `new_in_process*` | `StandaloneHost` keeps `dev_api`, `apply_miniapp_shell`, `observe_window_activation`, and `observe_window_close`, uses `PresentationStore::in_memory()` by default (scoped by `GPUI_TOOLKIT_APP_ID` / `miniapp.app_name` when `GPUI_TOOLKIT_DATA_DIR` or `GPUI_TOOLKIT_APP_ID` is set), omits `"Simulation jobs"`, and omits the sidebar with `desktop_sidebar_reserve = 0.0`, `navigation_reserve = 0.0`, and `section_heading_reserve = 0.0` when `chrome == None` or (`chrome == Auto` and `sections.len() <= 1`). |
| `AppChromeMode` (`ui_ir.rs`, `#[serde(rename_all = "snake_case")]`) | `Auto`, `None`, `Sidebar` | `None` (deserialized as `Option<AppChromeMode>`) | Additive `schema_version == 1` optional field on `PythonAppIr`. `None` suppresses section navigation even for multi-section apps. |
| `App(root=..., chrome=...)` (Python, `app.py`) | `root: Any | None`, `chrome: Literal["auto", "none", "sidebar"] | None` | `root = None`, `chrome = None` | When `root` is provided with empty `sections`, `App.to_spec()` emits `[Section(id="main", label=title, content=root)]` and omits `"chrome"` when `None`. Providing both `root` and non-empty `sections` raises `ValueError`. |

## Session `asyncio` loop and `--gpui-serve` bootstrap { #session-lifecycle-model }

```text
App.run() desktop launch:
  GPUI_TOOLKIT_DUMP_IR == "1"           -> print(json.dumps(self.to_spec())), return
  GPUI_TOOLKIT_SESSION == "1"
    or GPUI_TOOLKIT_EMBEDDED_SESSION    -> self.serve(), return
  GPUI_TOOLKIT_EXEC == "1"
    or non---gpui-serve host binary     -> os.execv(host, [host, script, *sys.argv[1:]])
  Default desktop mode:
    proc = Popen([host, "--gpui-serve"], stdin=PIPE, stdout=PIPE)
    try:
      self.serve(input_stream=proc.stdout, output_stream=proc.stdin)
    finally:
      close pipes; wait on proc with bounded timeout (terminate -> kill on hang)
      raise RuntimeError if proc.returncode not in (0, None)

App.serve() persistent asyncio loop:
  loop = asyncio.new_event_loop()
  thread = Thread(target=_run_event_loop, args=(loop,), name="gpui-asyncio-loop", daemon=True)
  -> handshake: Initialize -> Ready -> on_session_ready(context) -> Snapshot
  -> never hold SessionContext._publication_lock across await or run_coroutine_threadsafe(...).result()
  -> every awaitable handler (on_session_ready, on_action, on_scene2d_event,
     on_tick, on_effect_result, on_command_result, on_profiler_sample,
     on_session_shutdown):
       asyncio.run_coroutine_threadsafe(_await_outcome(result), loop).result()
  -> on "shutdown" OR input_stream EOF:
       run on_session_shutdown -> executor.shutdown(wait=True, cancel_futures=True)
       -> cancel pending background tasks with bounded timeout -> shutdown_asyncgens
       -> loop.call_soon_threadsafe(loop.stop) -> thread.join() -> loop.close()
```

`HostMessage::Initialize` (`crates/gpui-python-runtime/src/session.rs`) adds two optional `#[serde(default, skip_serializing_if = "Option::is_none")]` fields for `--gpui-serve` reverse-pipe launches:

- `resource_directory: Option<String>`
- `resource_token: Option<String>`

`SessionContext.__init__` checks `resource_directory` / `resource_token` kwargs (passed by `App.serve()` from the `Initialize` payload) before reading `GPUI_TOOLKIT_RESOURCE_DIR` / `GPUI_TOOLKIT_RESOURCE_TOKEN`.

## Incremental IR patch and undo model { #incremental-patch-model }

`PythonAppIr::apply_patch_ops_incremental(&mut self, ops: &[PatchOp]) -> Result<IncrementalPatchReport, UiIrError>` executes without cloning `PythonAppIr` or `serde_json::Value`:

| `PatchOp` variant | In-place mutation | Undo record (`PatchUndo`) | Validation scope |
| :--- | :--- | :--- | :--- |
| `Set { id, property, value }` | Mutates single target `UiNode` (taking child slots temporarily for container nodes) | `RestoreNode { path, prev_node }` | Target node JSON property existence, `"id"` tree-wide uniqueness if `property == "id"`, child-subtree depth/count/ID/table collection if child-bearing key, plus single-node `validate()` at node depth |
| `Replace { id, node }` | Deserializes single `UiNode` and swaps target | `RestoreNode { path, prev_node }` | Subtree `validate()` at depth, live transaction node count <= `10_000`, live transaction ID uniqueness, descendant table collection |
| `Insert { parent_id, index, node }` | Deserializes single `UiNode` and inserts at `parent.children[index]` | `RemoveInserted { parent_id, index }` | Subtree depth <= `64 - parent_depth`, live transaction node count <= `10_000`, live transaction ID uniqueness |
| `Remove { id }` | Removes node from parent `children` | `RestoreRemoved { parent_id, index, node }` | Target parent/node existence, descendant ID/table removal tracking |
| `Reorder { parent_id, child_ids }` | Reorders `parent.children` in place by index permutation | `RestoreOrder { parent_id, prev_indices }` | Exact permutation of existing child IDs |
| `Scene2DReplace { id, scene }` | Replaces `Scene2DWidgetNode.scene` in place | `RestoreScene2D { id, prev_scene }` | `scene.validate()` and `scene.revision > current.revision` |
| `Scene2DPatch { id, patch }` | Applies `Scene2DCache` delta directly onto `Scene2DWidgetNode.scene` | `RestoreScene2D { id, prev_scene }` | `Scene2DCache::apply_patch` revision and node limits |
| 9 `MeshPlot` ops | Mutates `MeshPlotNode.spec` (`serde_json::Map`) in place | `RestoreMeshPlotSpec { id, prev_spec }` | Single `MeshPlotSpec::from_value` + `validate_mesh_plot_spec_resources` |

`IncrementalPatchReport` records `touched_table_ids: Vec<String>`, `touched_table_ptrs: Vec<usize>`, `removed_ids: Vec<String>`, `structural_mutation: bool`, `touched_mesh_plots: Vec<String>`, and `scene2d_ids_changed: bool`. `PythonIrShowcase::apply_patch_message` keys `table_rows` by `(TableCacheKey, usize, usize)` (`Id(String)` for named tables, `AnonPtr(*const TableNode)` for anonymous tables), invalidates only affected entries (preserving untouched ID-keyed tables), reads `&self.app` directly in `dev_api.rs` / `record_mesh_resource_error` / pruning helpers, updates `self.app_value` only when present and only after typed, resource, and `sync_mesh_plot_resource_refs` checks succeed, and runs `undo.rollback(&mut app)` on failure.

## `python-surface.toml` capability and `gpui-px` mapping { #surface-mapping-model }

| Crate | Disposition(s) | Python target | Verification test path |
| :--- | :--- | :--- | :--- |
| `gpui-mesh` | `direct`, `declarative` | `gpui_toolkit.mesh`, `gpui_toolkit.meshplot` | `crates/gpui-python-runtime/python/tests/test_mesh.py`, `test_meshplot.py` |
| `gpui-dataset-transformation` | `direct` | `gpui_toolkit.mesh` | `crates/gpui-python-runtime/python/tests/test_mesh.py` |
| `gpui-scene3d` | `declarative`, `host-owned` | `gpui_toolkit.scene3d`, `gpui_toolkit.meshplot` | `crates/gpui-python-runtime/python/tests/test_scene3d.py`, `test_meshplot.py` |
| `gpui-foreign-parent` | `non-consumer` | `gpui_toolkit.platform` | `crates/gpui-python-runtime/python/tests/test_platform.py` |
| `gpui-linux-foreign` | `platform-unavailable` | `gpui_toolkit.platform` | `crates/gpui-python-runtime/python/tests/test_platform.py` |
| `gpui-win-foreign` | `platform-unavailable` | `gpui_toolkit.platform` | `crates/gpui-python-runtime/python/tests/test_platform.py` |
| `gpui-web-foreign` | `platform-unavailable` | `gpui_toolkit.platform` | `crates/gpui-python-runtime/python/tests/test_platform.py` |
| `gpui-macos-platform-view` | `platform-unavailable` | `gpui_toolkit.platform` | `crates/gpui-python-runtime/python/tests/test_platform.py` |

All `2,418` `gpui-px` symbols in `python-rustdoc-inventory.json` map to `direct` (pure numerical helpers such as `ColorScale`, `ColorRange`, `ChartInteraction`, `treemap_layout`, `decimation`), `translated` (declarative chart/meshplot builders, annotations, legend/colorbar configs, themes, and error/summary data models exposed in `gpui_toolkit.{px,accessibility,charts,meshplot}`), `host-owned` (GPUI `IntoElement`/`Render` methods and host state objects), or `intentionally-excluded` (`gpui_px::visual_regression`, `gpui_px::interaction::qa_report`, `gpui_px::interaction::misc::gpui_render`), guarded by `[[rustdoc_completion_scope]]` entries per `gpui_px` module.

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI (`PythonAppIr`), `Scene2D`, `Scene3D`, and `MeshPlot` schemas rendered by `gpui-python-runtime`. | [Host chrome and single-page IR model](#chrome-model) |
