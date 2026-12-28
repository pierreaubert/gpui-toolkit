# Quickstart verification: Standalone Python host, incremental IR patching, and parity manifest

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `013-python-host-ir-parity`
* **Specification:** `specs/013-python-host-ir-parity/spec.md`

## Verifying local Rust targets and unit tests { #verify-rust-local }

On macOS hosts without Xcode's `MetalToolchain`, verify core IR/session tests and `host_view` / showcase typechecking via non-Metal targets:

```bash
cargo test -p gpui-python-runtime --lib
cargo check -p gpui-python-runtime --features embedded
cargo check -p gpui-python-runtime --features showcase --target aarch64-apple-ios-sim
```

## Verifying Python runtime and host bootstrap suites { #verify-python }

Run the full Python `unittest` suite from the repository root:

```bash
PYTHONPATH=crates/gpui-python-runtime/python python3 -m unittest discover -s crates/gpui-python-runtime/python/tests
```

## Verifying surface parity and rustdoc classification gates { #verify-parity }

Check that all 32 inventoried crates have capability rows, `capabilities.py` matches `python-surface.toml`, and all `2,418` `gpui-px` rustdoc symbols are classified:

```bash
python3 scripts/check_python_surface.py
python3 scripts/check_python_v2_surface.py
python3 scripts/generate_python_capabilities.py --check
PYTHONPATH=scripts python3 -m unittest discover -s scripts/tests -p 'test_python_*.py'
```

## Verifying `MetalToolchain`-dependent showcase and live smoke targets { #verify-metal-ci }

On a host or Continuous Integration ([CI](#glossary-ci)) runner equipped with `MetalToolchain` (or Linux/Windows desktop):

```bash
cargo test -p gpui-python-runtime --features showcase
cargo test -p gpui-python-runtime --features embedded,_python-extension
cargo build --release -p gpui-python-runtime --features showcase --bin gpui-python-host
python3 scripts/python_games_smoke.py target/release/gpui-python-host
```

## Verifying safety and documentation audits { #verify-safety-docs }

Run the writing-kit audit script (available at `/Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py` and `/Users/pierre/.gemini/antigravity-cli/brain/2e219a61-ec84-4bda-a386-082d2c4c9cf7/scratch/audit_doc.py`) along with unsafe-policy checks:

```bash
python3 scripts/qa_unsafe_policy.py
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/013-python-host-ir-parity/spec.md
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/013-python-host-ir-parity/plan.md
```

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated test and build runners equipped with full platform SDKs such as `MetalToolchain`. | [Verifying `MetalToolchain`-dependent showcase and live smoke targets](#verify-metal-ci) |
