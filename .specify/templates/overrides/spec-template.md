# Specification: [SUBSYSTEM OR FEATURE NAME]

* **Author:** [AUTHOR]
* **Date:** [YYYY-MM-DD]
* **Version:** 0.1.0
* **Status:** Draft
* **Partition / branch:** `[###-short-name]`
* **Owning crates:** `[crates/gpui-...]`

## Scope and architectural role { #scope-and-role }

[1-2 paragraphs stating the problem this subsystem or feature solves within `gpui-toolkit`, its position in the crate dependency graph, what it guarantees to callers, and what is explicitly out of scope.]

## Developer and consumer scenarios { #scenarios }

### Scenario 1: [Primary capability] (Priority: P1) { #scenario-1 }

[Describe how a Rust application author, Python developer, plugin host, or CLI agent uses this capability.]

- **Priority rationale:** [State why this slice is P1 and standalone.]
- **Independent test:** [Name the exact crate test, showcase binary, or CLI command that proves this scenario in isolation.]
- **Acceptance criteria:**
  1. **Given** [precondition], **When** [API call, input event, or CLI invocation], **Then** [observable state, return value, or rendered artifact].
  2. **Given** [edge or failure input], **When** [operation executes], **Then** [deterministic error or fallback behavior].

### Scenario 2: [Secondary capability] (Priority: P2) { #scenario-2 }

[Describe the second independently testable workflow.]

- **Priority rationale:** [State why this slice follows P1.]
- **Independent test:** [Exact verification target.]
- **Acceptance criteria:**
  1. **Given** [precondition], **When** [action], **Then** [expected outcome].

### Edge cases and failure modes { #edge-cases }

- **Invalid or untrusted input:** [Bounds on NaN/empty values, parser depth, byte size, or malformed handles.]
- **Resource lifecycle and eviction:** [Behavior on window close, cache eviction, texture replacement, or thread exit.]
- **Target unavailability:** [Behavior on unsupported OS targets, headless CI, or WebAssembly (`wasm32`) without blocking GPU polls.]

## Functional requirements { #functional-requirements }

- **FR-001:** `[Component]` `MUST` [deterministic, testable requirement].
- **FR-002:** `[Component]` `MUST` [deterministic, testable requirement].
- **FR-003:** `[Component]` `MUST NOT` [prohibited behavior such as `unsafe` outside FFI allowlists, blocking host threads, or unbounded caches].

## Key entities and public contracts { #entities-and-contracts }

- **`[PrimaryTypeOrTrait]`:** [Role, ownership model, thread-affinity, and invariants. Detailed signatures belong in Annex A or `contracts/`.]
- **`[SecondaryTypeOrSchema]`:** [Role, serialization or schema version contract, and relationship to upstream/downstream crates.]

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading:** [Specify `#![forbid(unsafe_code)]` status or explicit `scripts/qa_unsafe_policy.py` FFI boundary rules.]
- **Allocation and frame budget:** [Steady-state `AllocationBudget` and hot-path complexity bounds.]
- **Platform and WASM matrix:** [Supported targets among macOS, Linux, Windows, iOS, tvOS, Android, WebGPU WASM, and foreign-parent plugin hosts.]
- **Python / IR parity disposition:** [How this surface maps into `python-surface.toml` (`direct`, `declarative`, `command`, `event`, `opaque`, `host-owned`, `platform-unavailable`, or `non-consumer`).]

## Success criteria { #success-criteria }

- **SC-001:** [Measurable verification outcome, e.g., test suite, dry-run package check, visual diff threshold, or latency/allocation ceiling.]
- **SC-002:** [Measurable cross-platform, accessibility, or parity outcome.]

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- [Preconditions inherited from workspace MSRV 1.100, `sotf-3rdparties` GPUI pin, or platform SDKs.]

### Known gaps and audit backlog { #known-gaps }

- **GAP-001 (`[P0|P1|P2]`):** [Verified discrepancy, missing capability, or performance bottleneck observed in current code or audits, with target file path.]

---

## Annex A: Normative API and contract catalog { #annex-a-contracts }

| Symbol or artifact | Crate / path | Feature gate | Stability / lane | Contract summary |
| :--- | :--- | :--- | :--- | :--- |
| `[Type/fn/CLI]` | `crates/...` | `default` | `beta` | [Exact behavior and error/panic conditions] |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Unit and contract tests | `cargo test -p <crate>` | Exit code 0 with zero warnings |
| Host lint and safety | `just lint-host && python3 scripts/qa_unsafe_policy.py` | Zero Clippy or unsafe-policy violations |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored from Zed via `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
