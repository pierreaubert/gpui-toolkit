# Quickstart verification: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `014-abi-foreign-parent-hardening`
* **Specification:** `specs/014-abi-foreign-parent-hardening/spec.md`

## Verifying Apple C ABI headers and `gpui-au` / `gpui-ios` contracts { #verify-apple-contracts }

Run the workspace Apple contract lane plus `gpui-ios` host library tests and C header checks:

```bash
just qa-apple-host-contracts
cargo test -p gpui-ios --lib
clang -fsyntax-only -x c crates/gpui-au/include/gpui_au.h
clang -fsyntax-only -x c crates/gpui-ios/include/gpui_ios.h
clang -fsyntax-only -x c crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h
clang -fsyntax-only -x c crates/gpui-showcase/tvos/ShowcaseTV/BridgingHeader.h
clang -fsyntax-only -x c crates/gpui-python-runtime/mobile/ios/PythonMobileApp/BridgingHeader.h
```

## Verifying browser foreign-canvas provider and WASM closure { #verify-web-foreign }

Run host unit tests for `gpui-foreign-parent` and `gpui-web-foreign`, then check the full `wasm32-unknown-unknown` target closure:

```bash
cargo test -p gpui-foreign-parent
cargo test -p gpui-web-foreign
just wasm-check
```

## Verifying `gpui-macos-platform-view` locally and with `MetalToolchain` { #verify-macos-platform-view }

On hosts without Xcode's `MetalToolchain`, verify library compilation and C header syntax:

```bash
cargo check -p gpui-macos-platform-view --lib
clang -fsyntax-only -x c crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h
```

On macOS runners with `MetalToolchain` installed (`xcodebuild -downloadComponent MetalToolchain`), also run the full test suite and example check:

```bash
cargo test -p gpui-macos-platform-view
cargo check -p gpui-macos-platform-view --examples
```

## Verifying unsafe policy and spec-kit doc audits { #verify-policy-docs }

```bash
python3 scripts/qa_unsafe_policy.py
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/014-abi-foreign-parent-hardening/spec.md
python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/014-abi-foreign-parent-hardening/plan.md
```

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C calling convention and type layout exported by `gpui-au`, `gpui-ios`, and `gpui-macos-platform-view`. | [Verifying Apple C ABI headers and `gpui-au` / `gpui-ios` contracts](#verify-apple-contracts) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), the browser compilation target verified by `just wasm-check`. | [Verifying browser foreign-canvas provider and WASM closure](#verify-web-foreign) |
