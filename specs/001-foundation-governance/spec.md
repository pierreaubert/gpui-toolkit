# Specification: Foundation, profiling, and release governance

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 1.1.0
* **Status:** Synchronized after Tracks 1-4 (`011`-`014`) and Track 5 (`M1`, `M8`) (workspace `0.12.0`)
* **Partition / branch:** `001-foundation-governance`
* **Owning crates:** `crates/gpui-profiler`, `crates/gpui-release-gates`, `crates/gpui-toolkit`
* **Companion workspace files:** `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `RELEASE.md`, `scripts/qa_unsafe_policy.py`

## Scope and architectural role { #scope-and-role }

Partition `001` establishes the zero-dependency bottom layer and the top-level release governance umbrella of the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace. It owns three Cargo packages (`gpui-profiler`, `gpui-release-gates`, and `gpui-toolkit`) together with the workspace-wide Cargo profiles, Minimum Supported Rust Version ([MSRV](#glossary-msrv)) pin, `sotf-3rdparties` fork lockstep rules, `cargo-deny` source and license gates, and the first-party `unsafe` Rust boundary scanner.

`gpui-profiler` provides opt-in heap allocation counting and fail-closed allocation budgets with zero GPUI dependencies so leaf and UI crates can enforce steady-state zero-allocation hot paths. `gpui-release-gates` encodes per-crate stability tiers, ordered `crates.io` publish waves, platform capability versus executed evidence matrices, RustSec advisory triage, and vendored patch provenance as executable Rust data structures rather than prose checklists. `gpui-toolkit` re-exports constituent product and tooling crates behind 19 Cargo feature flags while keeping itself `publish = false` until constituent packages graduate through their release gates. Widget behavior, rendering pipelines, and language-binding protocols are out of scope for this partition and belong to partitions `002` through `010`.

## Developer and consumer scenarios { #scenarios }

### Scenario 1: Steady-state allocation profiling and fail-closed budgets (Priority: P1) { #scenario-1 }

A toolkit or application developer instruments a render, layout, or mesh-preparation loop with `AllocProbe` or `ThreadAllocProbe` and asserts an `AllocationBudget` in integration tests while keeping production builds free of counting overhead when `global-allocator` is disabled.

- **Priority rationale:** Wave-1 `crates.io` publication (`gpui-profiler`) and workspace performance gates (`just qa-perf`) depend directly on deterministic allocation telemetry.
- **Independent test:** `cargo test -p gpui-profiler` and `cargo test -p gpui-profiler --features global-allocator`.
- **Acceptance criteria:**
  1. **Given** a binary compiled with `gpui-profiler/global-allocator`, **When** `AllocProbe::sample_labeled("render")` executes around heap allocations, **Then** the returned `LabeledAllocSample` records exact `bytes`, total `count` (`allocations + reallocations`), and `reallocs` without double-counting positive reallocation growth, updates `peak_bytes()`, and exports valid RFC 4180 Comma-Separated Values ([CSV](#glossary-csv)) or Chrome Trace JSON.
  2. **Given** a binary compiled without `global-allocator`, **When** `AllocProbe::sample` runs, **Then** it records the `'static` label with zero heap allocations and returns zeroed counters, while `AllocationBudget::contains` returns `false` and `AllocationBudget::assert_contains` panics with an explicit missing-instrumentation message rather than reporting a false pass.
  3. **Given** a `ThreadAllocProbe` shared across worker threads, **When** worker threads call `sample`, use `enter_thread()`, or exit without calling `forget_current_thread()`, **Then** per-thread baselines and peaks remain isolated from other threads' baseline state, RAII `ThreadAllocGuard` and the TLS exit sentinel reclaim exited threads automatically, and `tracked_thread_count()` returns to zero after teardown.

### Scenario 2: Machine-readable release, stability, and platform-evidence auditing (Priority: P1) { #scenario-2 }

A maintainer or automated Continuous Integration ([CI](#glossary-ci)) runner queries `gpui-release-gates` before cutting a `crates.io` wave or a reproducible source-beta Release Candidate ([RC](#glossary-rc)) bundle to verify that prose release notes, dry-run packaging commands, and platform support claims match executed evidence.

- **Priority rationale:** Prevents premature `crates.io` uploads, broken dependency waves, and overstated cross-platform or accessibility support claims.
- **Independent test:** `cargo test -p gpui-release-gates` and `just qa-release-contract`.
- **Acceptance criteria:**
  1. **Given** `publish_plan()`, `release_packaging_report()`, `release_notes_report()`, `release_qa_matrix()`, and `platform_capability_matrix()`, **When** any entry has status `Deferred`, `BlockedByPredecessor`, `Partial`, `ManualRequired`, or `ExternalGate`, **Then** `all_release_ready()` and `all_passed()` return `false` and `blocking_entries()` enumerates every unresolved blocker.
  2. **Given** `platform_capability_matrix()`, **When** rendering Markdown or checking readiness across all 9 target runtimes (`linux-desktop`, `macos-desktop`, `windows-desktop`, `ios`, `android`, `tvos`, `auv3-host`, `wasm-browser`, and `foreign-parent-hosts`), **Then** declared capabilities (`Supported`, `Partial`, `NotApplicable`, `Unverified`) remain separate from the five executed booleans (`ci_compile`, `runtime_smoke`, `visual_diff`, `native_accessibility`, `performance`).
  3. **Given** a packaging row ID passed to `execute_packaging_entry(id)`, **When** its recorded command matches `cargo publish --dry-run -p <crate>`, **Then** `gpui-release-gates` splits arguments directly and spawns `cargo` without a shell, whereas manual or non-dry-run rows return `Ok(None)`.

### Scenario 3: Vendored fork provenance and dependency-origin enforcement (Priority: P2) { #scenario-3 }

A maintainer upgrades or audits the pinned `sotf-3rdparties` snapshot or runs `cargo deny` and `cargo audit` to verify license compliance, single-revision GPUI resolution, and upstream patch removal conditions.

- **Priority rationale:** Protects the workspace from dual-GPUI type mismatches, accidental GPL transitive dependencies, and unreviewed fork drift.
- **Independent test:** `cargo test -p gpui-release-gates vendored_patches` and `cargo deny check advisories bans licenses sources`.
- **Acceptance criteria:**
  1. **Given** `Cargo.lock` (or an explicit `SOTF_3RDPARTIES_DIR` override), **When** `sotf_third_parties_dir()` executes, **Then** it extracts the exact git revision of `sotf-gpui-toolkit-gpui` (ignoring distinct `[patch.crates-io]` revisions such as `block`), locates the matching Cargo checkout containing `gpui/crates/gpui/VENDORED.md`, and returns `Some(path)`.
  2. **Given** `vendored_patch_manifest()`, **When** iterating all 19 tracked patches (`bench_metrics`, `block`, `gpui`, `gpui_apple`, `gpui_linux`, `gpui_macos`, `gpui_macros`, `gpui_web`, `gpui_wgpu`, `gpui_windows`, `http_client`, `objc`, `path`, `perf`, `scheduler`, `sum_tree`, `util`, `util_macros`, and `zed-font-kit`), **Then** every entry specifies a relative in-checkout path, owner, review cadence in days, observable removal condition, delta command, and verification gate.
  3. **Given** `deny.toml`, **When** `cargo deny check sources licenses advisories` runs, **Then** any git dependency outside `https://github.com/pierreaubert/sotf-3rdparties`, any yanked crate, or any unapproved license (including GPL-3.0 `ztracing`/`zlog` removed from `sum_tree`) fails the build.

### Scenario 4: Aggregate feature selection and first-party unsafe boundary scanning (Priority: P2) { #scenario-4 }

A consumer imports multiple toolkit subsystems through `gpui-toolkit` feature flags, while workspace QA scans every `.rs` file under `crates/` to reject `unsafe` constructs outside explicit native Foreign Function Interface ([FFI](#glossary-ffi)) boundaries.

- **Priority rationale:** Preserves ergonomic single-dependency workspace consumption without weakening memory-safety isolation or forcing GPU/3D dependencies onto `charts-core` users.
- **Independent test:** `cargo test -p gpui-toolkit --all-features` and `python3 scripts/qa_unsafe_policy.py`.
- **Acceptance criteria:**
  1. **Given** `gpui-toolkit` with `default-features = false`, **When** a consumer enables `charts-core` alone, **Then** `gpui_d3rs` and `gpui_px` resolve without pulling `ui`, `release-gates`, or default WebGPU/Vello/3D features.
  2. **Given** any `.rs` file under `crates/` outside the 8 allowlisted FFI directories, 9 allowlisted FFI/mmap/Metal files, and 1 generated-template exemption in `scripts/qa_unsafe_policy.py`, **When** that file introduces `unsafe { ... }`, `unsafe fn`, `unsafe impl`, `unsafe trait`, or `unsafe extern`, **Then** `scripts/qa_unsafe_policy.py` exits non-zero with `path:line` diagnostics.

### Edge cases and failure modes { #edge-cases }

- **Mixed snapshot subtraction and counter saturation:** `AllocSnapshot::allocs()` and `delta_between` use `saturating_sub` so synthetic or out-of-order snapshots never underflow `usize`.
- **Probe bookkeeping isolation:** `ThreadAllocProbe::sample` snapshots process-wide counters before locking its internal `Mutex<HashMap<ThreadId, ThreadProbeState>>` and captures first-call thread baselines after `HashMap` insertion so internal map growth never inflates measured deltas.
- **Shell-injection prevention in gate runner:** `parse_executable_gate_command` rejects arbitrary binaries, non-`publish` subcommands, subcommands without `--dry-run`, `--allow-dirty`, or missing `-p`/`--package` selectors, and spawns `std::process::Command` directly without `sh -c`.
- **WASM debug-symbol stripping trap:** `[profile.wasm-release]` sets `strip = "debuginfo"` rather than `strip = "symbols"` because stripping all symbol sections before `wasm-bindgen` and `wasm-opt` removes the WebAssembly ([WASM](#glossary-wasm)) `target_features` custom section and breaks `+atomics`/`+bulk-memory` detection.
- **Apple mobile backtrace incompatibility:** Workspace `parking_lot` disables `deadlock_detection` and vendored `scheduler` target-gates `backtrace` off `ios`, `tvos`, `watchos`, and `visionos` because `backtrace 0.3` fails to compile against `libc >= 0.2.190` on Apple mobile targets.
- **Offline reproducible RC packaging:** `just release-rc <version>` refuses dirty worktrees, versions diverging from `[workspace.package]`, or pre-existing target directories, and emits byte-identical archives, SPDX 2.3 Software Bill of Materials ([SBOM](#glossary-sbom)) JSON, and `SHA256SUMS` across independent worktrees without network access.

## Functional requirements { #functional-requirements }

- **FR-001:** `gpui-profiler` `MUST` enforce `#![forbid(unsafe_code)]`, compile with zero GPUI or git dependencies, and remain `publish = true` for `crates.io` wave 1 under MSRV `1.100`.
- **FR-002:** When `global-allocator` is enabled, `gpui-profiler` `MUST` install `&stats_alloc::INSTRUMENTED_SYSTEM` as `#[global_allocator]` and report `bytes = stats.bytes_allocated`, `count = stats.allocations + stats.reallocations`, and `reallocs = stats.reallocations`.
- **FR-003:** `AllocationBudget::contains` `MUST` return `false` and `AllocationBudget::assert_contains` `MUST` panic whenever `global-allocator` is disabled, even when `max_count` and `max_bytes` are non-zero.
- **FR-004:** `AllocProbe::reset` `MUST` advance the baseline to `AllocSnapshot::now()` while preserving `peak_bytes()`, whereas `AllocProbe::reset_peak` `MUST` zero `peak_bytes()` without altering the baseline.
- **FR-005:** `AllocProbe` and `ThreadAllocProbe` `MUST` accept only `'static` string labels so sampling performs zero heap allocation, and `samples_to_csv` / `samples_to_chrome_trace` `MUST` escape RFC 4180 CSV specials (`,`, `"`, CR, LF) and RFC 8259 JSON control characters (`"`, `\`, `U+0000`..`U+001F`).
- **FR-006:** `gpui-release-gates` `MUST` have zero runtime dependencies, remain `publish = false` while blocking release gates exist, and expose `const fn` accessors (`crate_stability_manifest`, `publish_plan`, `release_packaging_report`, `release_qa_matrix`, `platform_capability_matrix`, `dependency_hygiene_report`, `release_notes_report`, `release_notes_artifact_report`, `vendored_patch_manifest`).
- **FR-007:** `PublishPlanStatus::is_release_ready` `MUST` return `true` only for `DryRunPassed`, `SourceReleaseReady`, and `Excluded`, treating `Deferred`, `BlockedByPredecessor`, and `PendingDryRun` as release-blocking for registry claims.
- **FR-008:** `PlatformCapabilityMatrix::all_release_ready` `MUST` return `true` if and only if every tracked platform has `blocker.is_none()` and all five `PlatformEvidence` flags (`ci_compile`, `runtime_smoke`, `visual_diff`, `native_accessibility`, `performance`) equal `true`.
- **FR-009:** `parse_executable_gate_command` `MUST` accept only `cargo publish` invocations containing both `--dry-run` and `-p` or `--package <crate>`, `MUST` reject `--allow-dirty`, and `execute_gate_argv` `MUST` execute without invoking a shell.
- **FR-010:** `sotf_third_parties_dir` `MUST` prioritize `SOTF_3RDPARTIES_DIR` when set, otherwise match the `sotf-gpui-toolkit-gpui` revision from the nearest ancestor `Cargo.lock` against `$CARGO_HOME/git/checkouts/sotf-3rdparties-*/*` using revision directory names of at least 7 characters, and require `gpui/crates/gpui/VENDORED.md` to exist in both paths.
- **FR-011:** Every `VendoredPatch` entry in `vendored_patch_manifest()` `MUST` use a relative `local_path` without leading `/` or `..` traversal segments.
- **FR-012:** Root `Cargo.toml` `MUST` pin all `sotf-3rdparties` GPUI-closure git dependencies (`gpui`, `gpui_apple`, `gpui_macos`, `gpui_linux`, `gpui_windows`, `gpui_wgpu`, `gpui_web`, `wgpu`, `vello`, `font-kit`, `objc`) to a single commit SHA so Cargo never compiles duplicate `gpui` crates.
- **FR-013:** `gpui-toolkit` `MUST` remain `publish = false`, gate `gpui_release_gates` re-exports behind `feature = "release-gates"` (included in `default` and `all`), and gate `pub use gpui_au` behind `all(feature = "au", target_os = "macos")`.
- **FR-014:** `scripts/qa_unsafe_policy.py` `MUST` scan every `crates/**/*.rs` file and reject Rust `unsafe` blocks, functions, traits, impls, and `extern` blocks outside `FFI_BOUNDARY_DIRS`, `FFI_BOUNDARY_FILES`, and `GENERATED_FFI_TEMPLATE_FILES`.
- **FR-015:** `deny.toml` `MUST` enforce `unknown-registry = "deny"`, `unknown-git = "deny"`, `yanked = "deny"`, allow git sources exclusively from `https://github.com/pierreaubert/sotf-3rdparties`, and restrict licenses to the 13 approved SPDX identifiers.

## Key entities and public contracts { #entities-and-contracts }

Detailed signatures, schema version constants, feature matrices, and allowlist paths appear in [Annex A](#annex-a-contracts) and [contracts/rust-public-api.md](contracts/rust-public-api.md).

- **`AllocSnapshot`, `AllocProbe`, `ThreadAllocProbe`, `AllocationBudget`, `LabeledAllocSample` (`gpui-profiler`):** Value and probe types for heap allocation measurement, per-thread delta tracking, fail-closed budget assertions, and CSV/Perfetto serialization.
- **`CrateStability` (`gpui-release-gates`):** Static 33-crate manifest pairing each library, backend, or app package with `AggregateFeature`, `StabilityLevel`, `PublishDecision`, `required_gate`, and `note`.
- **`PublishPlan`, `ReleasePackagingReport`, `ReleaseNotesReport`, `ReleaseNotesArtifactReport` (`gpui-release-gates`):** Schema-versioned reports sequencing registry waves, packaging evidence, and required changelog attachments.
- **`ReleaseQaMatrix` and `PlatformCapabilityMatrix` (`gpui-release-gates`):** Gate and 9-platform capability/evidence matrices preventing compile-only checks from masquerading as runtime or accessibility qualification.
- **`DependencyHygieneReport` and `VendoredPatchManifest` (`gpui-release-gates`):** Lockfile advisory triage ledger (`deny.toml` + `cargo-audit` exceptions) and 19-entry `sotf-3rdparties` patch provenance table.
- **`gpui-toolkit` feature graph:** 19 Cargo features (`default`, `ui`, `audio`, `charts-core`, `charts`, `themes`, `core`, `profiler`, `miniapp`, `design-tools`, `scaffolder`, `component-lab`, `python-runtime`, `tooling`, `au`, `ios`, `platform`, `release-gates`, `all`) controlling aggregate re-exports.

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading:** `gpui-profiler`, `gpui-release-gates`, and `gpui-toolkit` contain zero `unsafe` blocks and all three enforce `#![forbid(unsafe_code)]`. `AllocProbe` is `!Sync` by single-owner design (`&mut self`), whereas `ThreadAllocProbe` is `Send + Sync` over a `Mutex<HashMap<ThreadId, ThreadProbeState>>` while observing process-wide atomic counters in `stats_alloc`.
- **Allocation and frame budget:** `AllocProbe::sample` and `sample_labeled` perform zero heap allocations (`0` bytes, `0` calls). On `ThreadAllocProbe`, every sample after a thread's initial map registration performs zero heap allocations. All report accessors in `gpui-release-gates` are `const fn` returning `'static` slices with zero runtime allocation unless `to_markdown_table()` is called.
- **Platform and WASM matrix:** `gpui-profiler` and `gpui-release-gates` are pure standard-library Rust compatible with all Tier-1/2/3 targets including `wasm32-unknown-unknown`, iOS, tvOS, and Android (note that `sotf_third_parties_dir()` and `execute_packaging_entry()` exercise host filesystem and process spawning only during native QA tests). `gpui-toolkit` compiles across host platforms and target-gates `gpui-au` to `target_os = "macos"`.
- **Python / IR parity disposition:** Per `gpui-toolkit-python-full-surface-design.md` and `python-surface.toml`, `gpui-profiler` capabilities map to session profiling commands/reports, `gpui-release-gates` reports map to `direct` immutable value reports, and raw Cargo facade re-exports in `gpui-toolkit` are covered through their owning crates.

## Success criteria { #success-criteria }

- **SC-001:** `cargo test -p gpui-profiler` and `cargo test -p gpui-profiler --features global-allocator` pass 100 percent of unit and positive-control allocation tests with zero warnings.
- **SC-002:** `cargo package --locked --offline --no-verify -p gpui-profiler` (and `cargo publish --dry-run -p gpui-profiler` when online) succeeds from a clean commit with zero git or GPUI dependencies.
- **SC-003:** `cargo test -p gpui-release-gates` and `cargo test -p gpui-toolkit` pass all report invariants, uniqueness checks, `sotf-3rdparties` checkout resolution tests, and doctest readiness assertions.
- **SC-004:** `python3 scripts/qa_unsafe_policy.py` and `PYTHONPATH=scripts python3 -m unittest scripts.tests.test_qa_unsafe_policy` exit with code `0` across all 38 workspace packages.
- **SC-005:** `cargo deny check advisories bans licenses sources` passes with zero unapproved git origins, zero yanked dependencies, and zero unlicensed or GPL crates.
- **SC-006:** Two independent invocations of `just release-rc <version>` at the same clean commit produce byte-identical archives and matching `SHA256SUMS`.

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- Build and release runners provide Rust `1.100` (pinned in `rust-toolchain.toml`), plus nightly `rust-src` when building `wasm32-unknown-unknown` or Tier-3 `tvOS` targets with `-Z build-std`.
- Either `$CARGO_HOME/git/checkouts/sotf-3rdparties-*` has been populated by `cargo fetch`/`cargo check` or `SOTF_3RDPARTIES_DIR` points to a local `sotf-3rdparties` clone containing `gpui/crates/gpui/VENDORED.md`.
- Process-wide allocation tests serialize execution (for example via a test `Mutex`) because `stats_alloc::INSTRUMENTED_SYSTEM` aggregates counters across all concurrent threads in a process.

### Known gaps and audit backlog { #known-gaps }

- **GAP-001 (`Resolved` via Track 1 / Feature `011`, previously `P1` version metadata drift):** All 38 workspace members now inherit `version.workspace = true` (`0.12.0`), `crates/gpui-release-gates/src/{publish_plan,release_packaging,release_notes,release_qa,dependency_hygiene}.rs` refresh `reviewed_on` to `"2026-12-28"` with `0.12.0` evidence, and `README.md` tracks the `0.12.x` line.
- **GAP-002 (`Resolved` via Track 1 / Feature `011`, previously `P1` aggregate facade omissions):** `crates/gpui-toolkit/Cargo.toml` and `crates/gpui-toolkit/src/lib.rs` now re-export all 30 library crates tracked in `CRATE_STABILITY_MANIFEST` (adding `gpui-mesh`, `gpui-dataset-transformation`, `gpui-scene3d`, `gpui-layout-expr`, `gpui-toolkit-cli`, `gpui-android`, `gpui-macos-platform-view`, `gpui-foreign-parent`, `gpui-linux-foreign`, `gpui-win-foreign`, and `gpui-web-foreign`) and document excluded app/host-wrapper crates (`gpui-hello-web`, `gpui-showcase`, mobile hosts).
- **GAP-003 (`Resolved` via Track 1 / Feature `011`, previously `P2` unsafe-policy documentation drift):** `reviews/safety.md` now matches the 8 FFI directories, 9 audited files, and 1 generated-template entry in `scripts/qa_unsafe_policy.py`, and broken `README.md` links (`./qa.md`, `./docs/safety.md`, `./MIGRATION.md`) are resolved.
- **GAP-004 (`Resolved` via Track 5 / `M1`, previously `P2` `ThreadAllocProbe` thread-pool retention):** `crates/gpui-profiler/src/alloc_count.rs` now backs `ThreadAllocProbe` with `Arc<Mutex<HashMap<ThreadId, ThreadProbeState>>>`, registers a `Weak` pointer in a `thread_local!` exit sentinel on initial `ThreadId` insertion (pruning dead `Weak` entries on insert without touching `std::thread::current()` during TLS destruction), and adds `ThreadAllocGuard<'a>` via `enter_thread()`. Worker-thread exit and guard drop reclaim exited thread entries automatically while keeping steady-state `sample()` zero-allocation and preserving `forget_current_thread()`, `tracked_thread_count()`, and `#![forbid(unsafe_code)]` (`thread_probe_auto_cleans_exited_worker_threads` and `thread_alloc_guard_forgets_on_drop` pass).
- **GAP-005 (`External-Gated`, deferred `crates.io` wave-2/3 registry blockers):** Wave-1 packages (`gpui-layout-expr` and `gpui-profiler`) pass `cargo package --locked --offline --no-verify`, while `gpui-ui-kit-macros`, `gpui-pretext`, and `gpui-design` (`publish = false`) remain gated on external wave-1 `crates.io` uploads and `sotf-gpui-toolkit-gpui` publication.
- **GAP-006 (`External-Gated`, workspace lint ratchet backlog):** Root `Cargo.toml:203-318` (`[workspace.lints]`) suppresses 33 lints (`2` in `[workspace.lints.rust]`: `missing_debug_implementations` ~280 sites, `redundant_imports` ~240 sites, plus `31` in `[workspace.lints.clippy]`, including `allow_attributes_without_reason` 115 sites, `clone_on_ref_ptr` ~1,100 sites, `float_cmp` 82 sites, and `map_err_ignore` 70 sites). Workspace-wide lint promotion cannot be verified across `just lint-host` locally because `MetalToolchain` is absent on this host (`xcodebuild -showComponent MetalToolchain` fails, blocking `sotf-gpui-toolkit-gpui-apple`), and targeted non-Metal `cargo clippy -- -D warnings` runs on `gpui-mesh` (`needless_range_loop`, `manual_midpoint`, `chunks_exact_to_as_chunks`, `assigning_clones`) and `gpui-ios --target aarch64-apple-ios-sim` (`330` pre-existing lint errors) confirm per-crate triage plus a `MetalToolchain` CI runner are required before ratcheting `Cargo.toml`.

---

## Annex A: Normative API and contract catalog { #annex-a-contracts }

| Symbol or artifact | Crate / path | Feature gate | Stability / lane | Contract summary |
| :--- | :--- | :--- | :--- | :--- |
| `AllocSnapshot` | `crates/gpui-profiler/src/alloc_count.rs` | always compiled | `release-candidate` / wave 1 | Copy struct `{ bytes, count, reallocs }`; `now()`, `delta_since(start)`, `allocs() -> usize` (saturating `count - reallocs`). |
| `AllocationBudget` | `crates/gpui-profiler/src/alloc_count.rs` | always compiled | `release-candidate` / wave 1 | `zero(op)`, `new(op, max_count, max_bytes)`, `contains(measured)` (false without `global-allocator`), `assert_contains(measured)` (panics without `global-allocator` or on overflow). |
| `AllocProbe` | `crates/gpui-profiler/src/alloc_count.rs` | always compiled | `release-candidate` / wave 1 | Single-owner delta probe: `new()`, `reset()`, `sample(&'static str)`, `sample_labeled(&'static str)`, `last_label()`, `peak_bytes()`, `reset_peak()`. |
| `ThreadAllocProbe`, `ThreadAllocGuard` | `crates/gpui-profiler/src/alloc_count.rs` | always compiled | `release-candidate` / wave 1 | `Sync` per-`ThreadId` probe with TLS exit-sentinel cleanup and RAII `ThreadAllocGuard` (`enter_thread()`), `reset()`, `sample()`, `forget_current_thread()`, `tracked_thread_count()`. |
| `samples_to_csv` / `samples_to_chrome_trace` | `crates/gpui-profiler/src/alloc_count.rs` | always compiled | `release-candidate` / wave 1 | Zero-dependency RFC 4180 CSV (`label,bytes,count,allocs,reallocs\n`) and Perfetto/Chrome-Trace JSON (`ph: "X"`, `cat: "alloc"`) exporters. |
| `crate_stability_manifest` | `crates/gpui-release-gates/src/stability.rs` | always compiled | `internal-only` | `const fn() -> &'static [CrateStability]` covering 33 workspace crates with `AggregateFeature`, `StabilityLevel`, and `PublishDecision`. |
| `publish_plan` | `crates/gpui-release-gates/src/publish_plan.rs` | always compiled | `internal-only` | Schema v1 (`gpui-toolkit-publish-plan`), 12 ordered entries, `all_release_ready()`, `blocking_entries()`, `to_markdown_table()`. |
| `release_packaging_report` / `execute_packaging_entry` | `crates/gpui-release-gates/src/{release_packaging,gate_execution}.rs` | always compiled | `internal-only` | Schema v2 (`gpui-toolkit-release-packaging`), 12 lane entries plus shell-free `cargo publish --dry-run -p <crate>` argv runner. |
| `release_qa_matrix` / `platform_capability_matrix` | `crates/gpui-release-gates/src/release_qa.rs` | always compiled | `internal-only` | Schema v1 (`gpui-toolkit-release-qa-matrix` across 15 gates; `gpui-toolkit-platform-capability-matrix` across 9 runtimes). |
| `dependency_hygiene_report` | `crates/gpui-release-gates/src/dependency_hygiene.rs` | always compiled | `internal-only` | Schema v1 (`gpui-toolkit-dependency-hygiene`), 7 checks + 7 RustSec advisory triage rows bound to `deny.toml`. |
| `release_notes_report` / `release_notes_artifact_report` | `crates/gpui-release-gates/src/release_notes.rs` | always compiled | `internal-only` | Schema v1 (`gpui-toolkit-release-notes` across 13 lanes; `gpui-toolkit-release-note-artifacts` across 11 attachments). |
| `vendored_patch_manifest` / `sotf_third_parties_dir` | `crates/gpui-release-gates/src/vendored_patches.rs` | always compiled | `internal-only` | Schema v1 (`gpui-toolkit-vendored-patches`), 19 active patches and `Cargo.lock`-verified `sotf-3rdparties` checkout resolver. |
| `gpui-toolkit` facade | `crates/gpui-toolkit/src/lib.rs` | 19 Cargo features | `internal-only` | Re-exports `gpui-release-gates` (under `release-gates`) and 18 constituent workspace crates across `ui`, `audio`, `charts-core`, `charts`, `themes`, `tooling`, and `platform`. |
| `scripts/qa_unsafe_policy.py` | `scripts/qa_unsafe_policy.py` | Python QA lane | workspace gate | Authoritative scanner enforcing first-party `unsafe` isolation across `crates/**/*.rs`. |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Profiler unit and shim suite | `cargo test -p gpui-profiler` | Exit code 0; zero-counter shim and fail-closed `AllocationBudget` tests pass |
| Profiler counting-allocator suite | `cargo test -p gpui-profiler --features global-allocator` | Exit code 0; positive-control, delta, peak, CSV, Chrome-Trace, and per-thread tests pass |
| Wave-1 offline package check | `cargo package --locked --offline --no-verify -p gpui-profiler` | Produces clean `.crate` archive with zero git or GPUI dependencies |
| Release-gates contract suite | `cargo test -p gpui-release-gates` | Exit code 0; stability, publish, packaging, QA, platform, hygiene, release-notes, and vendored-patch tests pass |
| Facade feature and doctest check | `cargo test -p gpui-toolkit && cargo check -p gpui-toolkit --no-default-features --features charts-core` | Exit code 0; doctests and minimal feature closures compile without warnings |
| First-party unsafe boundary check | `python3 scripts/qa_unsafe_policy.py && PYTHONPATH=scripts python3 -m unittest scripts.tests.test_qa_unsafe_policy` | Exit code 0; zero unallowlisted `unsafe` constructs |
| Dependency origin and license check | `cargo deny check advisories bans licenses sources` | Exit code 0; only `crates.io` and `sotf-3rdparties` sources with approved SPDX licenses |
| Specification writing-kit audit | `python3 ~/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/001-foundation-governance/spec.md` | Exit code 0 with `0 issue(s)` |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, the automated build, lint, visual-diff, and contract runners executing `just qa` recipes. | [Scenario 2: Machine-readable release, stability, and platform-evidence auditing](#scenario-2) |
| <a id="glossary-csv"></a>**CSV** | Comma-Separated Values formatted per RFC 4180 by `gpui_profiler::samples_to_csv`. | [Scenario 1: Steady-state allocation profiling and fail-closed budgets](#scenario-1) |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the native ABI boundary to which `scripts/qa_unsafe_policy.py` restricts first-party `unsafe` Rust. | [Scenario 4: Aggregate feature selection and first-party unsafe boundary scanning](#scenario-4) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored from Zed `v1.25.2` in `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`), enforced across `[workspace.package]` and `rust-toolchain.toml`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-rc"></a>**RC** | Release Candidate, the offline reproducible archive bundle generated under `target/release/gpui-toolkit-<version>-rc/`. | [Scenario 2: Machine-readable release, stability, and platform-evidence auditing](#scenario-2) |
| <a id="glossary-sbom"></a>**SBOM** | Software Bill of Materials, emitted in SPDX 2.3 JSON format during `just release-rc`. | [Edge cases and failure modes](#edge-cases) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), built with `[profile.wasm-release]` (`strip = "debuginfo"`, `panic = "abort"`). | [Edge cases and failure modes](#edge-cases) |
