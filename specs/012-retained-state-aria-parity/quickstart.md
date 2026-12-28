# Quickstart verification: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `012-retained-state-aria-parity`
* **Specification:** `specs/012-retained-state-aria-parity/spec.md`

## Verifying local non-Metal library builds { #verify-non-metal }

On macOS hosts without Xcode's `MetalToolchain`, verify all five affected crates using their non-Metal `--lib` feature sets:

```bash
cargo check -p gpui-ui-kit --lib
cargo check -p gpui-audio-kit --no-default-features --lib
cargo check -p gpui-d3rs --no-default-features --lib
cargo check -p gpui-d3rs --no-default-features --features vello-gpui,gpu-2d,gpu-3d,gpu-compute --lib
cargo check -p gpui-px --no-default-features --lib
cargo check -p gpui-px --no-default-features --features gpu-3d --lib
cargo check -p gpui-scene3d --no-default-features --features png,gpu --lib
cargo check -p gpui-scene3d --features png,gpui-gpu --lib
```

## Verifying full test suites and Metal-blocked targets { #verify-full-tests }

On macOS hosts lacking `MetalToolchain`, `gpui-px --features gpui` (which pulls `dep:gpui-miniapp` -> `gpui_macos` -> `gpui_apple`), `vello-metal`/`gpu-metal`, and all `cargo test` invocations (which activate `[dev-dependencies]` containing `gpui-miniapp` or `gpui_macos` or `gpui_apple`) fail in `sotf-gpui-toolkit-gpui-apple`. Run these on a host or CI runner with `MetalToolchain` installed (or a Linux/Windows runner for portable `wgpu` targets):

```bash
cargo check -p gpui-px --no-default-features --features gpui,gpu-3d --lib
cargo test -p gpui-ui-kit --lib --tests
cargo test -p gpui-ui-kit --features bench --test allocation_contracts
cargo test -p gpui-audio-kit --lib --tests
cargo test -p gpui-audio-kit --test allocation_contracts
RUST_TEST_THREADS=1 cargo test -p gpui-d3rs
cargo test -p gpui-d3rs --test colormap_palette_tests --features gpu-3d
cargo test -p gpui-px -- --test-threads=1
cargo test -p gpui-scene3d --features "png gpui-gpu"
```

## Verifying safety, WASM clocks, and documentation gates { #verify-gates }

```bash
python3 scripts/qa_unsafe_policy.py
python3 scripts/qa_wasm_clock.py
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/012-retained-state-aria-parity/spec.md
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/012-retained-state-aria-parity/plan.md
```

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated build and test runners with full platform SDK toolchains. | [Verifying full test suites on Metal-capable hosts](#verify-full-tests) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting browser WebGPU without native clocks or blocking polls. | [Verifying safety, WASM clocks, and documentation gates](#verify-gates) |
