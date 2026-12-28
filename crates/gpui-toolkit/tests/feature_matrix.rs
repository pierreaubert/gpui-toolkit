//! Aggregate feature-matrix checks for the `gpui-toolkit` facade.
//!
//! The facade's only job is wiring features to crates, so these tests prove
//! the wiring compiles rather than trusting `Cargo.toml` by inspection:
//!
//! - [`stability_manifest_covers_every_aggregate_feature`] runs whenever the
//!   `release-gates` feature is enabled (included in `default` and `all`) and
//!   pins the stability manifest to the [`AggregateFeature`] enum.
//! - The `*_resolves` tests only compile when their feature is enabled; they
//!   prove each individual and umbrella feature actually re-exports its crates.
//!   Run the matrix explicitly, e.g.:
//!
//! ```sh
//! cargo test -p gpui-toolkit --features all
//! cargo check -p gpui-toolkit --no-default-features
//! cargo check -p gpui-toolkit --no-default-features --features profiler
//! cargo check -p gpui-toolkit --no-default-features --features charts-core
//! cargo check -p gpui-toolkit --no-default-features --features layout-expr
//! cargo check -p gpui-toolkit --no-default-features --features charts-3d
//! cargo check -p gpui-toolkit --no-default-features --features toolkit-cli
//! cargo check -p gpui-toolkit --no-default-features --features foreign-parent
//! cargo check -p gpui-toolkit --no-default-features --features core
//! cargo check -p gpui-toolkit --no-default-features --features tooling
//! ```

#[cfg(feature = "release-gates")]
use gpui_toolkit::{AggregateFeature, crate_stability_manifest};

#[cfg(feature = "release-gates")]
#[test]
fn stability_manifest_covers_every_aggregate_feature() {
    let manifest = crate_stability_manifest();
    assert!(!manifest.is_empty());
    for feature in [
        AggregateFeature::Core,
        AggregateFeature::Ui,
        AggregateFeature::Audio,
        AggregateFeature::Charts,
        AggregateFeature::Themes,
        AggregateFeature::Tooling,
        AggregateFeature::Platform,
        AggregateFeature::Ios,
    ] {
        assert!(
            manifest
                .iter()
                .any(|entry| entry.aggregate_feature == feature),
            "stability manifest has no entry for aggregate feature `{}`",
            feature.as_str()
        );
    }
}

#[cfg(feature = "release-gates")]
const EXCLUDED_APP_CRATES: &[&str] = &["gpui-hello-web", "gpui-showcase", "gpui-toolkit"];

#[cfg(feature = "release-gates")]
const EXCLUDED_MOBILE_HOST_WRAPPERS: &[&str] = &[
    "gpui-showcase-ios",
    "gpui-showcase-tvos",
    "gpui-showcase-android",
    "gpui-python-mobile-ios",
    "gpui-python-mobile-android",
];

#[cfg(feature = "release-gates")]
#[test]
fn stability_manifest_is_reconciled_with_facade() {
    let facade_manifest = include_str!("../Cargo.toml");
    let facade_lib = include_str!("../src/lib.rs");

    for entry in crate_stability_manifest() {
        let dep_decl = format!("{} = {{", entry.crate_name);
        if EXCLUDED_APP_CRATES.contains(&entry.crate_name) {
            assert!(
                !facade_manifest.contains(&dep_decl),
                "excluded app/facade crate `{}` must not be a dependency of gpui-toolkit",
                entry.crate_name
            );
            assert!(
                facade_lib.contains(entry.crate_name),
                "excluded crate `{}` must be documented in crates/gpui-toolkit/src/lib.rs",
                entry.crate_name
            );
            continue;
        }

        assert!(
            facade_manifest.contains(&dep_decl),
            "library crate `{}` from CRATE_STABILITY_MANIFEST is missing from crates/gpui-toolkit/Cargo.toml",
            entry.crate_name
        );

        let rust_ident = entry.crate_name.replace('-', "_");
        let reexport_stmt = format!("pub use {rust_ident};");
        let renamed_stmt = format!("pub extern crate d3rs as {rust_ident};");
        let mod_reexport = format!("pub use {rust_ident}::{{");
        assert!(
            facade_lib.contains(&reexport_stmt)
                || facade_lib.contains(&renamed_stmt)
                || facade_lib.contains(&mod_reexport),
            "library crate `{}` is missing a public re-export in crates/gpui-toolkit/src/lib.rs",
            entry.crate_name
        );
    }

    for wrapper in EXCLUDED_MOBILE_HOST_WRAPPERS {
        assert!(
            facade_lib.contains(wrapper),
            "excluded mobile host wrapper `{wrapper}` must be documented in crates/gpui-toolkit/src/lib.rs"
        );
    }
}

#[cfg(feature = "release-gates")]
#[test]
fn gates_reexport_through_facade() {
    // Back-compat: pre-split `gpui_toolkit::release_qa_matrix` paths resolve.
    assert!(!gpui_toolkit::release_qa_matrix().all_passed());
    assert!(!gpui_toolkit::crate_stability_manifest().is_empty());
    assert!(!gpui_toolkit::vendored_patch_manifest().patches.is_empty());
}

#[cfg(feature = "layout-expr")]
#[test]
fn layout_expr_feature_resolves() {
    use gpui_toolkit::gpui_layout_expr as _;
}

#[cfg(feature = "ui")]
#[test]
fn ui_aggregate_resolves() {
    use gpui_toolkit::gpui_builder as _;
    use gpui_toolkit::gpui_design as _;
    use gpui_toolkit::gpui_keybinding as _;
    use gpui_toolkit::gpui_layout_expr as _;
    use gpui_toolkit::gpui_pretext as _;
    use gpui_toolkit::gpui_ui_kit as _;
    use gpui_toolkit::gpui_ui_kit_macros as _;
}

#[cfg(feature = "audio")]
#[test]
fn audio_aggregate_resolves() {
    use gpui_toolkit::gpui_audio_kit as _;
}

#[cfg(feature = "charts-core")]
#[test]
fn charts_core_resolves() {
    use gpui_toolkit::gpui_d3rs as _;
    use gpui_toolkit::gpui_px as _;
}

#[cfg(feature = "mesh")]
#[test]
fn mesh_feature_resolves() {
    use gpui_toolkit::gpui_mesh as _;
}

#[cfg(feature = "dataset-transformation")]
#[test]
fn dataset_transformation_feature_resolves() {
    use gpui_toolkit::gpui_dataset_transformation as _;
    use gpui_toolkit::gpui_mesh as _;
}

#[cfg(feature = "scene3d")]
#[test]
fn scene3d_feature_resolves() {
    use gpui_toolkit::gpui_mesh as _;
    use gpui_toolkit::gpui_scene3d as _;
}

#[cfg(feature = "charts-3d")]
#[test]
fn charts_3d_feature_resolves() {
    use gpui_toolkit::gpui_dataset_transformation as _;
    use gpui_toolkit::gpui_mesh as _;
    use gpui_toolkit::gpui_scene3d as _;
}

#[cfg(feature = "charts")]
#[test]
fn charts_aggregate_resolves() {
    use gpui_toolkit::gpui_d3rs as _;
    use gpui_toolkit::gpui_dataset_transformation as _;
    use gpui_toolkit::gpui_mesh as _;
    use gpui_toolkit::gpui_px as _;
    use gpui_toolkit::gpui_scene3d as _;
}

#[cfg(feature = "themes")]
#[test]
fn themes_aggregate_resolves() {
    use gpui_toolkit::gpui_themes as _;
}

#[cfg(feature = "profiler")]
#[test]
fn profiler_feature_resolves() {
    use gpui_toolkit::gpui_profiler as _;
}

#[cfg(feature = "miniapp")]
#[test]
fn miniapp_feature_resolves() {
    use gpui_toolkit::gpui_miniapp as _;
}

#[cfg(feature = "design-tools")]
#[test]
fn design_tools_feature_resolves() {
    use gpui_toolkit::gpui_design_tools as _;
}

#[cfg(feature = "scaffolder")]
#[test]
fn scaffolder_feature_resolves() {
    use gpui_toolkit::gpui_scaffolder as _;
}

#[cfg(feature = "component-lab")]
#[test]
fn component_lab_feature_resolves() {
    use gpui_toolkit::gpui_component_lab as _;
}

#[cfg(feature = "python-runtime")]
#[test]
fn python_runtime_feature_resolves() {
    use gpui_toolkit::gpui_python_runtime as _;
}

#[cfg(feature = "toolkit-cli")]
#[test]
fn toolkit_cli_feature_resolves() {
    use gpui_toolkit::gpui_toolkit_cli as _;
}

#[cfg(feature = "tooling")]
#[test]
fn tooling_aggregate_resolves() {
    use gpui_toolkit::gpui_component_lab as _;
    use gpui_toolkit::gpui_design_tools as _;
    use gpui_toolkit::gpui_miniapp as _;
    use gpui_toolkit::gpui_profiler as _;
    use gpui_toolkit::gpui_python_runtime as _;
    use gpui_toolkit::gpui_scaffolder as _;
    use gpui_toolkit::gpui_toolkit_cli as _;
}

#[cfg(feature = "android")]
#[test]
fn android_feature_resolves() {
    use gpui_toolkit::gpui_android as _;
}

#[cfg(feature = "foreign-parent")]
#[test]
fn foreign_parent_feature_resolves() {
    use gpui_toolkit::gpui_foreign_parent as _;
}

#[cfg(all(feature = "au", target_os = "macos"))]
#[test]
fn au_feature_resolves() {
    use gpui_toolkit::gpui_au as _;
}

#[cfg(all(feature = "macos-platform-view", target_os = "macos"))]
#[test]
fn macos_platform_view_feature_resolves() {
    use gpui_toolkit::gpui_macos_platform_view as _;
}

#[cfg(all(feature = "linux-foreign", target_os = "linux"))]
#[test]
fn linux_foreign_feature_resolves() {
    use gpui_toolkit::gpui_linux_foreign as _;
}

#[cfg(all(feature = "win-foreign", target_os = "windows"))]
#[test]
fn win_foreign_feature_resolves() {
    use gpui_toolkit::gpui_win_foreign as _;
}

#[cfg(all(feature = "web-foreign", target_family = "wasm"))]
#[test]
fn web_foreign_feature_resolves() {
    use gpui_toolkit::gpui_web_foreign as _;
}

#[cfg(feature = "ios")]
#[test]
fn ios_feature_resolves() {
    use gpui_toolkit::gpui_ios as _;
}

#[cfg(feature = "platform")]
#[test]
fn platform_aggregate_resolves() {
    use gpui_toolkit::gpui_android as _;
    #[cfg(target_os = "macos")]
    use gpui_toolkit::gpui_au as _;
    use gpui_toolkit::gpui_foreign_parent as _;
    use gpui_toolkit::gpui_ios as _;
    #[cfg(target_os = "linux")]
    use gpui_toolkit::gpui_linux_foreign as _;
    #[cfg(target_os = "macos")]
    use gpui_toolkit::gpui_macos_platform_view as _;
    #[cfg(target_family = "wasm")]
    use gpui_toolkit::gpui_web_foreign as _;
    #[cfg(target_os = "windows")]
    use gpui_toolkit::gpui_win_foreign as _;
}
