# Public API and governance contracts: Partition 001

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.1
* **Partition:** `001-foundation-governance` (baseline `3a6f15ee`, Workstream 1 remediation applied)

## Allocation profiling contract (`gpui-profiler`) { #profiler-contract }

`crates/gpui-profiler` declares `#![forbid(unsafe_code)]` and `publish = true` with features `default = []` and `global-allocator = ["dep:stats_alloc"]`. All public items remain compiled under both feature configurations so instrumentation sites never require `#[cfg]` conditional blocks.

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AllocSnapshot {
    pub bytes: usize,
    pub count: usize,
    pub reallocs: usize,
}

impl AllocSnapshot {
    pub fn now() -> Self;
    #[must_use]
    pub const fn allocs(self) -> usize;
    pub fn delta_since(start: Self) -> Self;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationBudget {
    pub operation: &'static str,
    pub max_count: usize,
    pub max_bytes: usize,
}

impl AllocationBudget {
    pub const fn zero(operation: &'static str) -> Self;
    pub const fn new(operation: &'static str, max_count: usize, max_bytes: usize) -> Self;
    pub const fn contains(self, measured: AllocSnapshot) -> bool;
    #[track_caller]
    pub fn assert_contains(self, measured: AllocSnapshot);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabeledAllocSample {
    pub label: &'static str,
    pub snapshot: AllocSnapshot,
}

pub struct AllocProbe { /* private fields */ }
impl AllocProbe {
    pub fn new() -> Self;
    pub fn reset(&mut self);
    pub fn sample(&mut self, label: &'static str) -> AllocSnapshot;
    pub fn sample_labeled(&mut self, label: &'static str) -> LabeledAllocSample;
    #[must_use]
    pub const fn last_label(&self) -> Option<&'static str>;
    #[must_use]
    pub const fn peak_bytes(&self) -> usize;
    pub fn reset_peak(&mut self);
}

#[derive(Debug, Default)]
pub struct ThreadAllocProbe { /* Mutex<HashMap<ThreadId, ThreadProbeState>> */ }
impl ThreadAllocProbe {
    pub fn new() -> Self;
    pub fn reset(&self);
    pub fn sample(&self, label: &'static str) -> AllocSnapshot;
    pub fn sample_labeled(&self, label: &'static str) -> LabeledAllocSample;
    #[must_use]
    pub fn last_label(&self) -> Option<&'static str>;
    #[must_use]
    pub fn peak_bytes(&self) -> usize;
    pub fn reset_peak(&self);
    pub fn forget_current_thread(&self);
    #[must_use]
    pub fn tracked_thread_count(&self) -> usize;
}

#[must_use]
pub fn samples_to_csv(samples: &[LabeledAllocSample]) -> String;
#[must_use]
pub fn samples_to_chrome_trace(samples: &[LabeledAllocSample]) -> String;
```

## Release-gates schema and report contract (`gpui-release-gates`) { #release-gates-contract }

`crates/gpui-release-gates` declares `#![forbid(unsafe_code)]`, has zero runtime dependencies (`publish = false`), and exports eight versioned reports plus a shell-free dry-run command executor. Full report constant tables appear in [Annex A](#annex-a-report-schemas).

```rust
pub const SOTF_THIRD_PARTIES_GIT_URL: &str = "https://github.com/pierreaubert/sotf-3rdparties";
pub const SOTF_THIRD_PARTIES_DIR_ENV: &str = "SOTF_3RDPARTIES_DIR";

pub const fn crate_stability_manifest() -> &'static [CrateStability];
pub const fn publish_plan() -> PublishPlan;
pub const fn publish_plan_entries() -> &'static [PublishPlanEntry];
pub const fn release_packaging_report() -> ReleasePackagingReport;
pub const fn release_packaging_entries() -> &'static [ReleasePackagingEntry];
pub const fn release_qa_matrix() -> ReleaseQaMatrix;
pub const fn release_qa_gates() -> &'static [ReleaseQaGate];
pub const fn platform_capability_matrix() -> PlatformCapabilityMatrix;
pub const fn platform_capabilities() -> &'static [PlatformCapability];
pub const fn dependency_hygiene_report() -> DependencyHygieneReport;
pub const fn dependency_hygiene_checks() -> &'static [DependencyHygieneCheck];
pub const fn dependency_advisory_triage() -> &'static [DependencyAdvisoryTriage];
pub const fn release_notes_report() -> ReleaseNotesReport;
pub const fn release_notes_entries() -> &'static [ReleaseNotesEntry];
pub const fn release_notes_artifact_report() -> ReleaseNotesArtifactReport;
pub const fn release_notes_artifacts() -> &'static [ReleaseNotesArtifact];
pub const fn vendored_patch_manifest() -> VendoredPatchManifest;
pub const fn vendored_patches() -> &'static [VendoredPatch];
pub fn sotf_third_parties_dir() -> Option<std::path::PathBuf>;

pub fn parse_executable_gate_command(command: &str) -> Option<ExecutableGateCommand>;
pub fn execute_gate_argv(command: &ExecutableGateCommand) -> std::io::Result<GateExecutionOutput>;
pub fn execute_packaging_entry(id: &str) -> std::io::Result<Option<GateExecutionOutput>>;
```

## Aggregate feature contract (`gpui-toolkit`) { #facade-contract }

`crates/gpui-toolkit` declares `#![forbid(unsafe_code)]`, remains `publish = false`, and exposes constituent crates behind opt-in Cargo feature boundaries. Note that `gpui-d3rs` is re-exported under the alias `pub extern crate d3rs as gpui_d3rs` because its library target is named `d3rs`. Exact feature expansions appear in [Annex B](#annex-b-facade-features).

## Workspace profiles and unsafe-boundary allowlist { #profiles-and-unsafe }

Root `Cargo.toml` defines five build profiles (`dev`, `release`, `dist`, `size`, and `wasm-release`), while `scripts/qa_unsafe_policy.py` enforces the authoritative allowlist of Foreign Function Interface ([FFI](#glossary-ffi)) directories and files tabulated in [Annex C](#annex-c-unsafe-allowlist).

---

## Annex A: Report schemas in `gpui-release-gates` { #annex-a-report-schemas }

| Report struct | `report_type` constant | `schema_version` | Readiness predicate | Row count (`HEAD`) |
| :--- | :--- | :---: | :--- | :---: |
| `PublishPlan` | `gpui-toolkit-publish-plan` | `1` | `all_release_ready()` | 12 |
| `ReleasePackagingReport` | `gpui-toolkit-release-packaging` | `2` | `all_release_ready()` | 12 |
| `ReleaseQaMatrix` | `gpui-toolkit-release-qa-matrix` | `1` | `all_passed()` / `blocking_entries()` | 15 |
| `PlatformCapabilityMatrix` | `gpui-toolkit-platform-capability-matrix` | `1` | `all_release_ready()` / `blocking_entries()` | 9 |
| `DependencyHygieneReport` | `gpui-toolkit-dependency-hygiene` | `1` | `all_release_ready()` (checks and advisories) | 7 checks / 7 advisories |
| `ReleaseNotesReport` | `gpui-toolkit-release-notes` | `1` | `all_release_ready()` | 13 |
| `ReleaseNotesArtifactReport` | `gpui-toolkit-release-note-artifacts` | `1` | `blocking_artifacts().count() == 0` | 11 |
| `VendoredPatchManifest` | `gpui-toolkit-vendored-patches` | `1` | per-patch `verification_gate` | 19 |

## Annex B: Feature matrix in `gpui-toolkit` { #annex-b-facade-features }

| Feature | Implied features / dependencies | Re-exported symbols / crates |
| :--- | :--- | :--- |
| `default` | `ui`, `release-gates` | Default UI closure plus `gpui_release_gates::*` |
| `ui` | `gpui-builder`, `gpui-design`, `gpui-keybinding`, `gpui-pretext`, `gpui-ui-kit`, `gpui-ui-kit-macros` | 6 UI/layout/design crates |
| `audio` | `ui`, `gpui-audio-kit` | `gpui_audio_kit` |
| `charts-core` | `gpui-d3rs` (`default-features = false`), `gpui-px` (`default-features = false`) | `gpui_d3rs` (`d3rs`), `gpui_px` (without WGPU/Vello/3D defaults) |
| `charts` | `ui`, `charts-core`, `gpui-d3rs/default`, `gpui-px/default` | Full GPU-accelerated `gpui_d3rs` and `gpui_px` |
| `themes` | `ui`, `gpui-themes` | `gpui_themes` |
| `core` | `audio`, `charts`, `themes` | Compatibility product-surface umbrella |
| `tooling` | `profiler`, `miniapp`, `design-tools`, `scaffolder`, `component-lab`, `python-runtime` | 6 individual opt-in support crates |
| `platform` | `au` (macOS-only re-export), `ios` | `gpui_au` (`target_os = "macos"`), `gpui_ios` |
| `release-gates` | `gpui-release-gates` | Flat re-export of all `gpui_release_gates` types and functions |
| `all` | `core`, `tooling`, `platform`, `release-gates` | Complete 19-crate facade surface |

## Annex C: Authoritative `scripts/qa_unsafe_policy.py` allowlist { #annex-c-unsafe-allowlist }

| Allowlist category | Path | Boundary justification |
| :--- | :--- | :--- |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-android/` | Android NDK / JNI activity and surface callbacks |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-au/` | macOS Audio Unit v3 Objective-C / C ABI view controller |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-ios/` | iOS / tvOS UIKit, Metal, and Objective-C runtime bridge |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-linux-foreign/` | X11 and Wayland C ABI plugin-host child surfaces |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-win-foreign/` | Win32 `HWND` `WS_CHILD` C ABI plugin-host windowing |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-showcase/android/` | Showcase Android JNI entrypoint |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-showcase/ios/` | Showcase iOS Swift/C staticlib entrypoint |
| `FFI_BOUNDARY_DIRS` | `crates/gpui-showcase/tvos/` | Showcase tvOS Swift/C staticlib entrypoint |
| `FFI_BOUNDARY_FILES` | `crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs` | Shared Metal `MTLBuffer::contents()` pointer writes |
| `FFI_BOUNDARY_FILES` | `crates/gpui-d3rs/src/vello2d/metal_draw.rs` | Zero-copy Vello2D `MTLDevice` / `MTLTexture` HAL compositing |
| `FFI_BOUNDARY_FILES` | `crates/gpui-foreign-parent/src/ffi.rs` | C ABI panic/null boundary helpers |
| `FFI_BOUNDARY_FILES` | `crates/gpui-macos-platform-view/src/lib.rs` | AppKit `NSView` handle wrapper and C ABI exports |
| `FFI_BOUNDARY_FILES` | `crates/gpui-macos-platform-view/src/host.rs` | AppKit superview attachment and frame application |
| `FFI_BOUNDARY_FILES` | `crates/gpui-macos-platform-view/examples/below_gpui.rs` | Example AppKit `NSView` construction |
| `FFI_BOUNDARY_FILES` | `crates/gpui-python-runtime/mobile/android/src/lib.rs` | Embedded CPython Android JNI entrypoint |
| `FFI_BOUNDARY_FILES` | `crates/gpui-python-runtime/mobile/ios/src/lib.rs` | Embedded CPython iOS C ABI entrypoint |
| `FFI_BOUNDARY_FILES` | `crates/gpui-python-runtime/src/dataset_frames.rs` | Read-only `memmap2::MmapOptions::map` on session-private `0600` frame file |
| `GENERATED_FFI_TEMPLATE_FILES` | `crates/gpui-scaffolder/src/lib.rs` | String templates emitting mobile FFI stubs (`#![forbid(unsafe_code)]` on crate) |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the native ABI boundary isolated by `scripts/qa_unsafe_policy.py`. | [Workspace profiles and unsafe-boundary allowlist](#profiles-and-unsafe) |
