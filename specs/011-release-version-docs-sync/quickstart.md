# Quickstart verification: Release metadata, version lockstep, facade reconciliation, and docs sync

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `011-release-version-docs-sync`
* **Specification:** `specs/011-release-version-docs-sync/spec.md`

## Verifying version lockstep and release gates { #verify-versions }

```bash
python3 scripts/sync_versions.py --check
PYTHONPATH=scripts python3 -m unittest scripts.tests.test_sync_versions
cargo test -p gpui-release-gates
cargo package --locked -p gpui-layout-expr
cargo package --locked -p gpui-profiler
```

## Verifying the reconciled gpui-toolkit facade { #verify-facade }

```bash
cargo check -p gpui-toolkit --no-default-features
cargo check -p gpui-toolkit --no-default-features --features charts-core
cargo tree -p gpui-toolkit --no-default-features --features charts-core
cargo check -p gpui-toolkit --no-default-features --features layout-expr
cargo check -p gpui-toolkit --no-default-features --features charts-3d
cargo check -p gpui-toolkit --no-default-features --features toolkit-cli
cargo check -p gpui-toolkit --no-default-features --features foreign-parent
cargo test -p gpui-toolkit --all-features
```

Confirm `cargo tree -p gpui-toolkit --no-default-features --features charts-core` omits `gpui-scene3d`, `gpui-mesh`, `gpui-dataset-transformation`, `gpui-ui-kit`, and `gpui-release-gates`.

## Verifying Style Dictionary theme interoperability { #verify-themes }

```bash
cargo test -p gpui-themes
cargo test -p gpui-design-tools
cargo test -p gpui-toolkit-cli
```

## Verifying documentation, safety policy, and spec audits { #verify-docs }

```bash
python3 scripts/qa_docs_policy.py
python3 scripts/qa_unsafe_policy.py
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py SPECS.md
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/011-release-version-docs-sync/spec.md
```

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-cli"></a>**CLI** | Command-Line Interface, referring to `gpui-toolkit-cli` and `gpui-design-tools` executables. | [Verifying Style Dictionary theme interoperability](#verify-themes) |
