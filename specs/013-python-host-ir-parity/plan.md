# Implementation plan: Standalone Python host, incremental IR patching, and parity manifest

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `013-python-host-ir-parity`
* **Specification:** `specs/013-python-host-ir-parity/spec.md`

## Summary { #summary }

Feature `013` executes Track 3 of the `gpui-toolkit` backlog (`SPECS.md` v1.4.0) across four coordinated workstreams:

1. Decouple `gpui-python-host` (`crates/gpui-python-runtime/bin/host.rs`) from `gpui-python-showcase` (`bin/showcase.rs`) by introducing `HostChromeMode` (`Showcase`, `StandaloneHost`, `ChromelessEmbedded`), `host_view::main_host()`, `AppChromeMode`, and single-page `App(root=..., chrome=...)` support with zero sidebar/navigation/heading layout reserves when chrome is omitted, scoped `PresentationStore`, `StandaloneHost` rules in `run_embedded_app`, and preserved `dev_api`, `MiniAppConfig` window syncing, and `gpui-python-showcase` chrome.
2. Replace per-event `asyncio.run()` in `App.serve()` (`crates/gpui-python-runtime/python/gpui_toolkit/app.py`) with a session-scoped persistent `asyncio` event loop thread (`asyncio.run_coroutine_threadsafe` without holding `_publication_lock` across `await`/cross-thread waits, running `on_session_shutdown` on EOF, and joining `ThreadPoolExecutor` workers before stopping the loop), replace `os.execv` in `App.run()` with `--gpui-serve` reverse-pipe child spawning (bounded `proc.wait()`/`terminate()`/`kill()`, synchronous `main_host()` shutdown/TempDir cleanup, clean `stdin` EOF exit, `VALIDATE_ONLY` stdout suppression, and optional `resource_directory` / `resource_token` in `HostMessage::Initialize`), and fix `[args...]` forwarding and `CARGO_MANIFEST_DIR` `PYTHONPATH` ordering in `crates/gpui-python-runtime/bin/showcase/python.rs`.
3. Replace full-`app_value` JSON cloning, full-`PythonAppIr` deserialization, and unconditional `self.table_rows.clear()` in `PythonIrShowcase::apply_patch_message` (`bin/showcase/python_ir_showcase.rs`) and `PythonAppIr::apply_patch_ops` (`src/ui_ir.rs`) with incremental in-place typed patching, live multi-op ID/count tracking, `Set` validation on `"id"` and child-bearing keys, reverse-order `PatchUndo` rollback, direct `&PythonAppIr` tree walks in `dev_api.rs` and error/pruning paths, post-validation `app_value` updates, and `TableCacheKey` surgical `TableRows` invalidation.
4. Add `[[capability]]` rows in `python-surface.toml` (and regenerate `crates/gpui-python-runtime/python/gpui_toolkit/capabilities.py`, verified by `inventory_without_disposition(data) == set()` in `scripts/tests/test_python_surface.py`) for all 8 unclassified crates (`gpui-dataset-transformation`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-macos-platform-view`, `gpui-mesh`, `gpui-scene3d`, `gpui-web-foreign`, `gpui-win-foreign`), expose missing typed `gpui-px` Python data/helper wrappers in `gpui_toolkit.{px,accessibility,charts,meshplot}`, and classify all `2,418` `gpui-px` symbols in `python-rustdoc-inventory.json` with `[[rustdoc_completion_scope]]` guards (`CONST-12`).

## Technical context { #technical-context }

- **Language and MSRV:** Rust 2024 edition (`rust-version = "1.100"`), Python 3.10+ (`abi3-py310`)
- **Affected workspace crates and files:** `crates/gpui-python-runtime` (`bin/host.rs`, `bin/showcase.rs`, `src/host_view.rs`, `src/ui_ir.rs`, `src/session.rs`, `src/python_extension.rs`, `bin/showcase/python.rs`, `bin/showcase/python_ir_showcase.rs`, `bin/showcase/dev_api.rs`, `bin/showcase/python_ir_lifecycle_tests.rs`, `python/gpui_toolkit/{app.py,px.py,accessibility.py,charts.py,meshplot.py,capabilities.py}`, `python/tests/`), `python-surface.toml`, `scripts/tests/test_python_surface.py`
- **External and fork dependencies:** Zero new dependencies added (`sotf-3rdparties` remains pinned at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395`, zero mandatory Python runtime dependencies)
- **Target platforms:** Desktop macOS, Linux, and Windows, plus embedded CPython mobile compatibility (`App.serve()` / `ui_ir`)
- **Testing and QA lanes:** `cargo test -p gpui-python-runtime --lib`, `cargo check -p gpui-python-runtime --features embedded`, `cargo check -p gpui-python-runtime --features showcase --target aarch64-apple-ios-sim`, Python `unittest` suite, `check_python_surface.py`, `check_python_v2_surface.py`, `generate_python_capabilities.py --check`, `qa_unsafe_policy.py`, plus `MetalToolchain` CI showcase/live smoke targets
- **Performance and allocation goals:** Zero full-IR JSON clones or full-IR re-parses per patch, surgical `TableRows` invalidation preserving untouched tables, zero extra thread-pool allocations per callback in `App.serve()`
- **Distribution lane impact:** Preserves `support-tooling` / `internal-or-app` crate stability and PyPI wheel `0.12.0` contract

## Constitution check { #constitution-check }

| Gate | Requirement | Status (`PASS` / `N/A` / `VIOLATION`) | Notes |
| :--- | :--- | :--- | :--- |
| `CONST-01` | Native GPUI elements and stable `ElementId` values | PASS | Incremental IR patching preserves deterministic `ElementId` values across frames |
| `CONST-02` | Explicit `window.drop_image` and window-scoped state | PASS | Existing `RenderImage` and retained state cleanup remain intact while `table_rows` invalidates surgically |
| `CONST-03` | Single `sotf-3rdparties` rev and vendored-patch manifest sync | PASS | No dependency pin changes |
| `CONST-04` | Ordered `publish_plan` locked dry-run compliance | N/A | `gpui-python-runtime` remains `publish = false` |
| `CONST-05` | `#![forbid(unsafe_code)]` or `qa_unsafe_policy.py` allowlist | PASS | `bin/host.rs` and `bin/showcase.rs` stay `#![forbid(unsafe_code)]`, `src/lib.rs` stays `#![deny(unsafe_code)]` |
| `CONST-06` | Total, panic-safe, non-blocking FFI boundaries | N/A | No C ABI entry points modified |
| `CONST-07` | Capabilities separated from executed platform evidence | PASS | Local `MetalToolchain` blocker for host `showcase` / `_python-extension` tests is explicitly separated from local `--lib` and `ios-sim` checks |
| `CONST-08` | Zero blocking GPU polls or native clocks on `wasm32` | N/A | Partition `007` is native-only |
| `CONST-09` | `gpui-toolkit-cli` `--json` envelope and `manifest --json` drift test | N/A | `gpui-toolkit-cli` is untouched |
| `CONST-10` | Input byte, depth, and allocation bounds on parsers/IO | PASS | Incremental `Insert` and `Replace` enforce `MAX_UI_NODE_DEPTH = 64` and `MAX_UI_NODES = 10_000` before committing |
| `CONST-11` | `AllocationBudget` and Criterion baseline compliance | PASS | Eliminating full-IR clone/re-parse and preserving untouched `TableRows` reduces per-patch allocations to `O(1)` for single-node updates |
| `CONST-12` | `python-surface.toml` disposition and IR validation | PASS | Closes 8 unclassified crates and all `2,418` `gpui-px` rustdoc symbols while preserving strict IR validation |

## Project structure { #project-structure }

### Specification artifacts

```text
specs/013-python-host-ir-parity/
├── spec.md              # Track 3 feature specification
├── plan.md              # Implementation plan
├── research.md          # Phase 0 findings and baseline probes
├── data-model.md        # Chrome modes, asyncio/serve flow, undo model, surface map
├── quickstart.md        # Verification commands
├── checklists/
│   └── requirements.md  # Specification quality checklist
└── tasks.md             # Ordered Track 3 implementation tasks
```

### Workspace source layout

```text
crates/gpui-python-runtime/
├── bin/{host.rs,showcase.rs}
├── bin/showcase/{dev_api.rs,python.rs,python_ir_showcase.rs,python_ir_lifecycle_tests.rs}
├── src/{host_view.rs,session.rs,ui_ir.rs}
└── python/
    ├── gpui_toolkit/{app.py,capabilities.py}
    └── tests/
python-surface.toml
```

## Complexity and exception tracking { #complexity-tracking }

No constitutional violations exist.

| Gate | Justification | Simpler alternative rejected because | Removal condition |
| :--- | :--- | :--- | :--- |
| `-` | `-` | `-` | `-` |

---

## Annex A: Phase deliverables and verification commands { #annex-a-deliverables }

| Phase | Artifact or check | Command |
| :--- | :--- | :--- |
| Phase 0 | `research.md` | Source inspection and baseline `cargo` / `unittest` / surface probes |
| Phase 1 | `data-model.md`, `quickstart.md`, `plan.md` | `python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/013-python-host-ir-parity/plan.md` |
| Phase 2 | `tasks.md` and implementation | Local `--lib`, `embedded`, `ios-sim`, Python `unittest`, `check_python_surface.py`, `check_python_v2_surface.py`, `qa_unsafe_policy.py` |

## Annex B: Glossary and acronyms { #annex-b-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI (`PythonAppIr`), `Scene2D`, `Scene3D`, and `MeshPlot` schemas rendered by `gpui-python-runtime`. | [Summary](#summary) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Technical context](#technical-context) |
