---
description: "Task breakdown for specs/013-python-host-ir-parity (Track 3)"
---

# Tasks: Standalone Python host, incremental IR patching, and parity manifest

* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Input:** Design documents from `/specs/013-python-host-ir-parity/`
* **Prerequisites:** `plan.md`, `spec.md`, `research.md`, `data-model.md`, `quickstart.md`

## Format: `[ID] [P?] [Story] Description`

- **[P]:** Safe to execute in parallel across disjoint files and crates
- **[Story]:** Scenario label from `spec.md` (`US1`..`US4`)

## Phase 1: Foundational schema and session contracts (`US1`, `US2`, `US3`)

- [X] T001 [P] [US1] Add additive `AppChromeMode` (`Auto`, `None`, `Sidebar`) and optional `chrome: Option<AppChromeMode>` field to `PythonAppIr` in `crates/gpui-python-runtime/src/ui_ir.rs`, plus `root` and `chrome` parameters on `App` in `crates/gpui-python-runtime/python/gpui_toolkit/app.py`
- [X] T002 [P] [US2] Add optional `#[serde(default, skip_serializing_if = "Option::is_none")] resource_directory` and `resource_token` fields to `Initialize` in `crates/gpui-python-runtime/src/session.rs` so `--gpui-serve` reverse-pipe sessions can configure `resource_mmap_frames`
- [X] T003 [US3] Implement `PythonAppIr::apply_patch_ops_incremental` with live multi-op ID/node-count tracking, `Set` validation on `"id"` and child-bearing keys, per-op `PatchUndo` rollback, single-node/subtree validation, descendant `Table` collection, depth/node-cap checks, and direct `&PythonAppIr` traversal helpers in `crates/gpui-python-runtime/src/ui_ir.rs`

## Phase 2: Decouple `gpui-python-host` from showcase chrome (`US1`)

- [X] T004 [US1] Introduce `HostChromeMode` (`Showcase`, `StandaloneHost`, `ChromelessEmbedded`), `PythonIrShowcase::new_standalone`, zero layout reserves (`desktop_sidebar_reserve`, `navigation_reserve`, `section_heading_reserve`) when chrome is omitted, scoped `PresentationStore` (`in_memory()` by default, scoped by `GPUI_TOOLKIT_APP_ID` / `miniapp.app_name` when `GPUI_TOOLKIT_DATA_DIR` or `GPUI_TOOLKIT_APP_ID` is set), `StandaloneHost` rules in `run_embedded_app`, and `host_view::main_host()` in `crates/gpui-python-runtime/src/host_view.rs` and `crates/gpui-python-runtime/bin/showcase/python_ir_showcase.rs` while keeping `dev_api`, window close, and `MiniAppConfig` hooks active
- [X] T005 [US1] Update `crates/gpui-python-runtime/bin/host.rs` to call `gpui_python_runtime::host_view::main_host()` directly (removing `#[path = "showcase.rs"]`), rejecting empty CLI invocations instead of falling back to `showcase.py` while keeping `crates/gpui-python-runtime/bin/showcase.rs` in `Showcase` mode
- [X] T006 [P] [US1] Add Rust and Python unit tests covering `App(root=..., chrome=...)`, `AppChromeMode` validation/defaults, `HostChromeMode::StandaloneHost` chrome suppression, and non-zero exit on missing script in `crates/gpui-python-runtime/src/ui_ir.rs`, `crates/gpui-python-runtime/bin/showcase/python_ir_lifecycle_tests.rs`, and `crates/gpui-python-runtime/python/tests/`

## Phase 3: Persistent `asyncio` loop in `App.serve()` and `--gpui-serve` in `App.run()` (`US2`)

- [X] T007 [US2] Replace per-event `asyncio.run()` in `App.serve()` (`crates/gpui-python-runtime/python/gpui_toolkit/app.py`) with a session-scoped persistent `asyncio` event loop thread (`asyncio.run_coroutine_threadsafe` without holding `SessionContext._publication_lock` across `await` or cross-thread waits, running `on_session_shutdown` on `"shutdown"` and `stdin` EOF, and joining `ThreadPoolExecutor` workers before cancelling tasks and closing the loop)
- [X] T008 [US2] Replace `os.execv` in `App.run()` (`crates/gpui-python-runtime/python/gpui_toolkit/app.py`) with `[host, "--gpui-serve"]` reverse-pipe subprocess execution inside the active Python process (reading optional `resource_directory` / `resource_token` from `Initialize`, bounded `proc.wait()` with `terminate()`/`kill()` cleanup, and `os.execv` fallback preserving `sys.argv[1:]` when `GPUI_TOOLKIT_EXEC=1` or non-`--gpui-serve` host binary)
- [X] T009 [US2] Add `--gpui-serve` reverse-session transport (clean `cx.quit()` on `stdin` EOF without `"Restart Python application"` screen, `GPUI_TOOLKIT_VALIDATE_ONLY` stdout suppression, and synchronous shutdown/TempDir cleanup in `main_host()` without detached reaper race), trailing `[args...]` forwarding (stripping a single optional `--` separator) for direct `gpui-python-host <script> [args...]` calls, `VIRTUAL_ENV`/`.venv` Python lookup, and non-shadowing `CARGO_MANIFEST_DIR` `PYTHONPATH` ordering in `crates/gpui-python-runtime/bin/showcase/python.rs`, `crates/gpui-python-runtime/bin/showcase/python_ir_showcase.rs`, and `crates/gpui-python-runtime/src/host_view.rs`
- [X] T010 [P] [US2] Add Python and Rust tests verifying persistent `asyncio` loop identity, no `_publication_lock` deadlock under `async def` + `context.patch()`, EOF shutdown, `App.run()` preserving `sys.argv[1:]` without module re-execution, and `--gpui-serve` handshake/EOF exit in `crates/gpui-python-runtime/python/tests/` and `crates/gpui-python-runtime/bin/showcase/python.rs`

## Phase 4: Incremental IR patching in `apply_patch_message` (`US3`)

- [X] T011 [US3] Refactor `PythonIrShowcase::apply_patch_message`, `dev_api.rs`, and `PythonIrShowcase` IR traversal helpers (`crates/gpui-python-runtime/bin/showcase/python_ir_showcase.rs`, `crates/gpui-python-runtime/bin/showcase/dev_api.rs`) to mutate `self.app` via `apply_patch_ops_incremental`, roll back on resource/ref validation errors, read `&self.app` directly in `dev_api.rs` / `record_mesh_resource_error` / pruning paths, update `self.app_value` only after typed, resource, and `sync_mesh_plot_resource_refs` checks succeed, and invalidate `self.table_rows` (`TableCacheKey::Id` / `AnonPtr`) only for affected tables and reallocated containers
- [X] T012 [P] [US3] Add unit tests verifying multi-op `Remove("x") + Insert("x")` and `Set` on `"id"` / child-bearing keys, reverse-order rollback parity, untouched `TableRows` `Rc` cache preservation across patches, and `app_value` consistency in `crates/gpui-python-runtime/src/ui_ir.rs` and `crates/gpui-python-runtime/bin/showcase/python_ir_lifecycle_tests.rs`

## Phase 5: Parity manifest and `gpui-px` rustdoc classification (`US4`)

- [X] T013 [P] [US4] Add `[[capability]]` rows for all 8 unclassified crates (`gpui-dataset-transformation`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-mesh`, `gpui-scene3d`, `gpui-web-foreign`, `gpui-win-foreign`) in `python-surface.toml` and regenerate `crates/gpui-python-runtime/python/gpui_toolkit/capabilities.py` via `scripts/generate_python_capabilities.py`
- [X] T014 [US4] Expose missing typed Python data/helper wrappers in `crates/gpui-python-runtime/python/gpui_toolkit/{px,accessibility,charts,meshplot}.py` (and `src/python_extension.rs` where appropriate) with unit tests in `crates/gpui-python-runtime/python/tests/`, and classify all `2,418` `gpui-px` symbols from `python-rustdoc-inventory.json` via `[[rustdoc_classification]]`, `[[rustdoc_classification_rule]]` (strictly for `visual_regression`, `qa_report`, `gpui_render`), and `[[rustdoc_completion_scope]]` entries in `python-surface.toml` so `gpui-px` has `0` open symbols without coarse fake mappings (`CONST-12`)
- [X] T015 [P] [US4] Update `scripts/tests/test_python_surface.py` (adding `self.assertEqual(surface.inventory_without_disposition(data), set())`) and `crates/gpui-python-runtime/python/tests/test_capabilities.py` for zero unclassified crates and zero open `gpui-px` symbols

## Phase 6: Final verification and doc audit

- [X] T016 Run `cargo test -p gpui-python-runtime --lib`, `cargo check -p gpui-python-runtime --features embedded`, `cargo check -p gpui-python-runtime --features showcase --target aarch64-apple-ios-sim`, `PYTHONPATH=crates/gpui-python-runtime/python python3 -m unittest discover -s crates/gpui-python-runtime/python/tests`, `python3 scripts/check_python_surface.py`, `python3 scripts/check_python_v2_surface.py`, `python3 scripts/generate_python_capabilities.py --check`, `PYTHONPATH=scripts python3 -m unittest discover -s scripts/tests -p 'test_python_*.py'`, `python3 scripts/qa_unsafe_policy.py`, and `/Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py` on all `specs/013-python-host-ir-parity/*.md` files, explicitly documenting `MetalToolchain`-blocked host showcase/extension targets

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI (`PythonAppIr`), `Scene2D`, `Scene3D`, and `MeshPlot` schemas rendered by `gpui-python-runtime`. | [Phase 1: Foundational schema and session contracts](#phase-1-foundational-schema-and-session-contracts-us1-us2-us3) |
