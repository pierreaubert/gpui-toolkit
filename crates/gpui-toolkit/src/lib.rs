#![forbid(unsafe_code)]

//! # GPUI Toolkit
//!
//! Convenience aggregate crate that re-exports all libraries in the
//! `gpui-toolkit` workspace so that a single dependency gives access to the
//! whole toolkit.
//!
//! This crate is intentionally unpublished while the workspace stabilizes
//! (`publish = false`; see `gpui-release-gates` docs for the publish story).
//! Its feature sets define the public boundary used by release QA:
//!
//! - `ui` (default): UI components, design, layout, `layout-expr`, text, and
//!   keybindings (`layout-expr` is also available standalone).
//! - `release-gates` (default): re-exports the dependency-free
//!   `gpui-release-gates` metadata; omitted under `default-features = false`.
//! - `audio`, `charts`, `charts-core`, `charts-3d`, and `themes`: opt-in
//!   product surfaces. `charts-core` exposes `gpui-d3rs` and `gpui-px` without
//!   GPU/Vello/3D defaults; `charts-3d` exposes `mesh` (`gpui-mesh`),
//!   `dataset-transformation` (`gpui-dataset-transformation`), and `scene3d`
//!   (`gpui-scene3d` with default features disabled); `charts` retains the full
//!   WGPU-backed 2D/3D defaults.
//! - `core`: compatibility aggregate containing `ui`, `audio`, `charts`, and
//!   `themes`.
//! - `profiler`, `miniapp`, `design-tools`, `scaffolder`, `component-lab`,
//!   `python-runtime`, and `toolkit-cli`: individual opt-in support crates,
//!   also grouped under the backwards-compatible `tooling` umbrella.
//! - `au` (macOS), `ios`, `android`, `foreign-parent`, `macos-platform-view`
//!   (macOS), `linux-foreign` (Linux), `win-foreign` (Windows), and
//!   `web-foreign` (WASM): platform and foreign-parent integration crates,
//!   grouped under `platform`.
//! - `all`: every aggregate feature.
//!
//! Application shells (`gpui-hello-web`, `gpui-showcase`) and mobile host
//! wrappers (`gpui-showcase-ios`, `gpui-showcase-tvos`,
//! `gpui-showcase-android`, `gpui-python-mobile-ios`,
//! `gpui-python-mobile-android`) are binary/host-bundle crates rather than
//! reusable Rust libraries and remain intentionally excluded from
//! `gpui-toolkit` re-exports.
//!
//! Release-QA metadata (`crate_stability_manifest`, `release_qa_matrix`, …)
//! lives in [`gpui_release_gates`](https://github.com/pierreaubert/gpui-toolkit)
//! and is re-exported here unchanged so existing `gpui_toolkit::…` paths keep
//! resolving. New code should import gates directly from `gpui-release-gates`
//! to avoid pulling the aggregate feature surface.
//!
//! ```rust
//! # #[cfg(feature = "release-gates")]
//! # {
//! use gpui_toolkit::{
//!     crate_stability_manifest, dependency_hygiene_report, publish_plan,
//!     release_notes_artifact_report, release_notes_report, release_packaging_report,
//!     release_qa_matrix,
//!     platform_capability_matrix,
//!     vendored_patch_manifest
//! };
//!
//! assert!(!crate_stability_manifest().is_empty());
//! assert!(dependency_hygiene_report().all_release_ready());
//! assert!(!publish_plan().all_release_ready());
//! assert!(!release_notes_report().all_release_ready());
//! assert!(!release_notes_artifact_report().blocking_artifacts().collect::<Vec<_>>().is_empty());
//! assert!(!release_packaging_report().all_release_ready());
//! assert!(!release_qa_matrix().all_passed());
//! assert!(!platform_capability_matrix().all_release_ready());
//! assert!(!vendored_patch_manifest().patches.is_empty());
//! # }
//! ```

// Release gates live in their own dependency-free crate; re-export the full
// surface here when `release-gates` is enabled (included in `default` and `all`)
// so `gpui_toolkit::release_qa_matrix` and friends keep working.
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    AggregateFeature, CRATE_STABILITY_MANIFEST, CrateStability, PublishDecision, StabilityLevel,
    crate_stability_manifest,
};
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    DEPENDENCY_HYGIENE_REPORT_TYPE, DEPENDENCY_HYGIENE_SCHEMA_VERSION, DependencyAdvisoryTriage,
    DependencyAdvisoryTriageStatus, DependencyHygieneCheck, DependencyHygieneReport,
    DependencyHygieneStatus, dependency_advisory_triage, dependency_hygiene_checks,
    dependency_hygiene_report,
};
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    ExecutableGateCommand, GateExecutionOutput, RELEASE_PACKAGING_REPORT_TYPE,
    RELEASE_PACKAGING_SCHEMA_VERSION, ReleasePackagingEntry, ReleasePackagingReport,
    ReleasePackagingStatus, execute_gate_argv, execute_packaging_entry,
    parse_executable_gate_command, release_packaging_entries, release_packaging_report,
};
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    PLATFORM_CAPABILITY_MATRIX_REPORT_TYPE, PLATFORM_CAPABILITY_MATRIX_SCHEMA_VERSION,
    PlatformCapability, PlatformCapabilityMatrix, PlatformCapabilityStatus, PlatformEvidence,
    RELEASE_QA_MATRIX_REPORT_TYPE, RELEASE_QA_MATRIX_SCHEMA_VERSION, ReleaseQaGate,
    ReleaseQaMatrix, ReleaseQaStatus, platform_capabilities, platform_capability_matrix,
    release_qa_gates, release_qa_matrix,
};
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    PUBLISH_PLAN_REPORT_TYPE, PUBLISH_PLAN_SCHEMA_VERSION, PublishPlan, PublishPlanEntry,
    PublishPlanStatus, publish_plan, publish_plan_entries,
};
#[cfg(feature = "release-gates")]
pub use gpui_release_gates::{
    RELEASE_NOTES_ARTIFACT_REPORT_TYPE, RELEASE_NOTES_REPORT_TYPE, RELEASE_NOTES_SCHEMA_VERSION,
    ReleaseNotesArtifact, ReleaseNotesArtifactReport, ReleaseNotesArtifactStatus,
    ReleaseNotesEntry, ReleaseNotesReport, ReleaseNotesStatus, release_notes_artifact_report,
    release_notes_artifacts, release_notes_entries, release_notes_report,
};
#[cfg(feature = "release-gates")]
#[doc(inline)]
pub use gpui_release_gates::{
    SOTF_THIRD_PARTIES_DIR_ENV, SOTF_THIRD_PARTIES_GIT_URL, VENDORED_PATCH_REPORT_TYPE,
    VENDORED_PATCH_SCHEMA_VERSION, VendoredPatch, VendoredPatchMaintenance, VendoredPatchManifest,
    VendoredPatchStatus, sotf_third_parties_dir, vendored_patch_manifest, vendored_patches,
};

#[cfg(feature = "android")]
pub use gpui_android;
#[cfg(all(feature = "au", target_os = "macos"))]
pub use gpui_au;
#[cfg(feature = "audio")]
pub use gpui_audio_kit;
#[cfg(feature = "ui")]
pub use gpui_builder;
#[cfg(feature = "component-lab")]
pub use gpui_component_lab;
#[cfg(feature = "charts-core")]
pub extern crate d3rs as gpui_d3rs;
#[cfg(feature = "dataset-transformation")]
pub use gpui_dataset_transformation;
#[cfg(feature = "ui")]
pub use gpui_design;
#[cfg(feature = "design-tools")]
pub use gpui_design_tools;
#[cfg(feature = "foreign-parent")]
pub use gpui_foreign_parent;
#[cfg(feature = "ios")]
pub use gpui_ios;
#[cfg(feature = "ui")]
pub use gpui_keybinding;
#[cfg(feature = "layout-expr")]
pub use gpui_layout_expr;
#[cfg(all(feature = "linux-foreign", target_os = "linux"))]
pub use gpui_linux_foreign;
#[cfg(all(feature = "macos-platform-view", target_os = "macos"))]
pub use gpui_macos_platform_view;
#[cfg(feature = "mesh")]
pub use gpui_mesh;
#[cfg(feature = "miniapp")]
pub use gpui_miniapp;
#[cfg(feature = "ui")]
pub use gpui_pretext;
#[cfg(feature = "profiler")]
pub use gpui_profiler;
#[cfg(feature = "charts-core")]
pub use gpui_px;
#[cfg(feature = "python-runtime")]
pub use gpui_python_runtime;
#[cfg(feature = "scaffolder")]
pub use gpui_scaffolder;
#[cfg(feature = "scene3d")]
pub use gpui_scene3d;
#[cfg(feature = "themes")]
pub use gpui_themes;
#[cfg(feature = "toolkit-cli")]
pub use gpui_toolkit_cli;
#[cfg(feature = "ui")]
pub use gpui_ui_kit;
#[cfg(feature = "ui")]
pub use gpui_ui_kit_macros;
#[cfg(all(feature = "web-foreign", target_family = "wasm"))]
pub use gpui_web_foreign;
#[cfg(all(feature = "win-foreign", target_os = "windows"))]
pub use gpui_win_foreign;
