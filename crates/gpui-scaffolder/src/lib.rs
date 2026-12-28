#![forbid(unsafe_code)]

use anyhow::{Context, Result, bail};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// The generated app must resolve the exact `gpui` crate instance the
/// path-based toolkit crates use; a second source with the same version
/// still builds a distinct crate and splits every shared type. These
/// constants mirror the workspace `gpui` dependency, and a test keeps
/// them in lockstep with the workspace manifest.
/// Mirrors the workspace `rust-version`; kept in lockstep by the same
/// test that pins the `gpui` constants.
const RUST_VERSION: &str = "1.100";
const GPUI_VERSION: &str = "0.2.3";
const GPUI_PACKAGE: &str = "sotf-gpui-toolkit-gpui";
const GPUI_GIT: &str = "https://github.com/pierreaubert/sotf-3rdparties";
const GPUI_REV: &str = "e2bd32ed1594103ad31a77b79ae078ff0cf8f395";
const BLOCK_PATCH_REV: &str = "5a4634af0916b5f53effa5ef6340efd90af32285";
const SCAFFOLD_TEMPLATE_VERSION: &str = "4";
/// Name of the native Rust scaffold template.
pub const DEFAULT_TEMPLATE: &str = "default";
/// Name of the Python-authored mobile app template (embedded `CPython` hosts,
/// no generated Rust crate; see `crates/gpui-python-runtime/mobile/`).
pub const PYTHON_MOBILE_TEMPLATE: &str = "python-mobile";
const PYTHON_MOBILE_GITIGNORE: &str = "/build/\n/target/\n__pycache__/\n/ios/app/gpui_toolkit/\n/ios/app/main_app.py\n/ios/build/\n/ios/lib/\n/ios/vendor/\n/android/gradle/app/src/main/assets/python/\n/android/gradle/app/src/main/assets/app/\n/android/gradle/app/src/main/assets/gpui_bundle_manifest.txt\n/android/gradle/app/src/main/jniLibs/\n/android/gradle/app/build/\n/android/gradle/.gradle/\n*.xcodeproj\n";
/// Toolkit crates a scaffolded app can reach transitively through its direct
/// path dependencies. The generated manifest patches each one to this
/// checkout so Cargo cannot mix crates.io and path copies of the same crate
/// (which split every shared trait and type in two).
const TOOLKIT_PATCH_CRATES: &[(&str, &str)] = &[
    ("gpui-android", "crates/gpui-android"),
    ("gpui-builder", "crates/gpui-builder"),
    ("gpui-d3rs", "crates/gpui-d3rs"),
    ("gpui-design", "crates/gpui-design"),
    ("gpui-foreign-parent", "crates/gpui-foreign-parent"),
    ("gpui-ios", "crates/gpui-ios"),
    ("gpui-layout-expr", "crates/gpui-layout-expr"),
    ("gpui-miniapp", "crates/gpui-miniapp"),
    ("gpui-pretext", "crates/gpui-pretext"),
    ("gpui-profiler", "crates/gpui-profiler"),
    ("gpui-ui-kit", "crates/gpui-ui-kit"),
    ("gpui-ui-kit-macros", "crates/gpui-ui-kit-macros"),
];
const TOOLKIT_ROOT_ENV: &str = "GPUI_TOOLKIT_ROOT";
const SCAFFOLD_GITIGNORE: &str =
    "/target/\n/ios/build/\n/ios/lib/\n.gradle/\n**/local.properties\n";
/// Toolkit-relative directory holding the Android Java host sources.
/// Every file in it must be copied: the sources reference each other.
#[cfg(any(not(feature = "mobile"), test))]
const GPUI_ANDROID_JAVA_DIR: &str = "crates/gpui-android/android/src/main/java/dev/gpui/mobile";
/// File names inside [`GPUI_ANDROID_JAVA_DIR`], in sorted order. The
/// sources-match test fails if the checkout gains a file not listed here.
const GPUI_ANDROID_JAVA_FILES: &[&str] = &[
    "FileLeaseRegistry.java",
    "GpuiAccessibilityNodeId.java",
    "GpuiActivity.java",
    "GpuiFileProvider.java",
    "GpuiForeign.java",
    "InputShadowBufferPolicy.java",
];

/// Embedded Android Java hosts, parallel to [`GPUI_ANDROID_JAVA_FILES`].
/// Gated behind the `mobile` feature (enabled by default) so `--help`-only
/// binaries can opt out with `--no-default-features` and load the same
/// sources from a toolkit checkout at runtime instead.
#[cfg(feature = "mobile")]
const GPUI_ANDROID_JAVA_EMBEDDED: &[&str] = &[
    include_str!("../../gpui-android/android/src/main/java/dev/gpui/mobile/FileLeaseRegistry.java"),
    include_str!(
        "../../gpui-android/android/src/main/java/dev/gpui/mobile/GpuiAccessibilityNodeId.java"
    ),
    include_str!("../../gpui-android/android/src/main/java/dev/gpui/mobile/GpuiActivity.java"),
    include_str!("../../gpui-android/android/src/main/java/dev/gpui/mobile/GpuiFileProvider.java"),
    include_str!("../../gpui-android/android/src/main/java/dev/gpui/mobile/GpuiForeign.java"),
    include_str!(
        "../../gpui-android/android/src/main/java/dev/gpui/mobile/InputShadowBufferPolicy.java"
    ),
];

#[derive(Debug, Clone)]
pub struct ScaffoldOptions {
    pub name: String,
    pub output_dir: PathBuf,
    pub force: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldedApp {
    pub app_dir: PathBuf,
    pub package_name: String,
    pub title: String,
}

/// Non-mutating scaffold plan. Paths are the exact files that a subsequent
/// `scaffold_app` call with the same options and flags would create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldPreview {
    pub app: ScaffoldedApp,
    pub files: Vec<PathBuf>,
}

/// Template and platform selection for a scaffold.
///
/// `ScaffoldOptions` is intentionally unchanged so existing callers keep
/// compiling; pass these flags to [`scaffold_app_with_flags`] or
/// [`preview_scaffold_with_flags`] to customize the generated project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldFlags {
    /// Template name: [`DEFAULT_TEMPLATE`] (native Rust app) or
    /// [`PYTHON_MOBILE_TEMPLATE`] (Python-authored iOS/Android app).
    pub template: String,
    /// Skip the iOS host (`ios/`, the `gpui-ios` dependency, iOS Just recipes).
    pub no_ios: bool,
    /// Skip the Android host (`android/`, the `gpui-android` dependency,
    /// Android Just recipes).
    pub no_android: bool,
}

impl Default for ScaffoldFlags {
    fn default() -> Self {
        Self {
            template: DEFAULT_TEMPLATE.to_owned(),
            no_ios: false,
            no_android: false,
        }
    }
}

impl ScaffoldFlags {
    /// Reject unknown templates before touching the filesystem.
    pub fn validate(&self) -> Result<()> {
        match self.template.as_str() {
            DEFAULT_TEMPLATE | PYTHON_MOBILE_TEMPLATE => Ok(()),
            other => bail!(
                "unknown template \"{other}\"; supported templates are \"{DEFAULT_TEMPLATE}\" and \"{PYTHON_MOBILE_TEMPLATE}\""
            ),
        }
    }

    /// Whether this scaffold generates a Python-authored mobile project.
    fn is_python_mobile(&self) -> bool {
        self.template == PYTHON_MOBILE_TEMPLATE
    }
}

/// Toolkit-relative dependency paths, derived from a single
/// [`relative_path`] ancestor walk (see [`toolkit_dependency_paths`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DependencyPaths {
    miniapp: PathBuf,
    ui_kit: PathBuf,
    ios: PathBuf,
    android: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppNames {
    directory_name: String,
    package_name: String,
    library_name: String,
    ffi_start_symbol: String,
    xcode_target_name: String,
    ios_source_dir: String,
    bundle_identifier: String,
    title: String,
    view_name: String,
}

pub fn scaffold_app(options: &ScaffoldOptions) -> Result<ScaffoldedApp> {
    scaffold_app_with_flags(options, &ScaffoldFlags::default())
}

/// Scaffold a project with explicit template/platform flags; see
/// [`ScaffoldFlags`]. With `dry_run` the request is validated but nothing is
/// created, deleted, or modified.
pub fn scaffold_app_with_flags(
    options: &ScaffoldOptions,
    flags: &ScaffoldFlags,
) -> Result<ScaffoldedApp> {
    flags.validate()?;
    let names = AppNames::new(&options.name)?;
    let output_dir = options
        .output_dir
        .canonicalize()
        .with_context(|| format!("failed to resolve {}", options.output_dir.display()))?;
    let app_dir = output_dir.join(&names.directory_name);

    check_existing_app_dir(&app_dir, options.force, options.dry_run)?;

    let toolkit_root = toolkit_root()?;
    #[cfg(not(feature = "mobile"))]
    if !flags.no_android {
        validate_android_java_sources_exist(&toolkit_root)?;
    }

    if options.dry_run {
        return Ok(ScaffoldedApp {
            app_dir,
            package_name: names.package_name,
            title: names.title,
        });
    }

    let entries = plan_scaffold_entries(&names, &app_dir, flags);
    let toolkit_relative = relative_path(&app_dir, &toolkit_root);
    let dependencies =
        (!flags.is_python_mobile()).then(|| toolkit_dependency_paths_from_base(&toolkit_relative));
    #[cfg(not(feature = "mobile"))]
    let java_sources = if flags.no_android {
        None
    } else {
        Some(android_java_sources(&toolkit_root)?)
    };

    let mut created_dirs = create_scaffold_directories(&app_dir, &names, flags)?;
    for (path, template) in &entries {
        let contents = render_template_file(
            *template,
            &names,
            flags,
            &toolkit_relative,
            dependencies.as_ref(),
            #[cfg(not(feature = "mobile"))]
            java_sources.as_deref(),
        )?;
        write_file_with_dirs(path, &contents, &mut created_dirs)?;
    }

    Ok(ScaffoldedApp {
        app_dir,
        package_name: names.package_name,
        title: names.title,
    })
}

/// Validate a scaffold request and enumerate its generated files without
/// creating, deleting, or modifying any project files.
pub fn preview_scaffold(options: &ScaffoldOptions) -> Result<ScaffoldPreview> {
    preview_scaffold_with_flags(options, &ScaffoldFlags::default())
}

/// Preview a scaffold with explicit template/platform flags; see
/// [`ScaffoldFlags`]. Never touches the filesystem beyond resolving paths.
pub fn preview_scaffold_with_flags(
    options: &ScaffoldOptions,
    flags: &ScaffoldFlags,
) -> Result<ScaffoldPreview> {
    flags.validate()?;
    let names = AppNames::new(&options.name)?;
    let output_dir = options
        .output_dir
        .canonicalize()
        .with_context(|| format!("failed to resolve {}", options.output_dir.display()))?;
    let app_dir = output_dir.join(&names.directory_name);

    // Same collision rules as `scaffold_app` in dry-run mode: validate, never
    // delete.
    check_existing_app_dir(&app_dir, options.force, true)?;

    let toolkit_root = toolkit_root()?;
    #[cfg(not(feature = "mobile"))]
    if !flags.no_android {
        validate_android_java_sources_exist(&toolkit_root)?;
    }
    #[cfg(feature = "mobile")]
    let _ = toolkit_root;

    let files = plan_scaffold_entries(&names, &app_dir, flags)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let app = ScaffoldedApp {
        app_dir,
        package_name: names.package_name,
        title: names.title,
    };
    Ok(ScaffoldPreview { app, files })
}

/// Enforce `--force` collision rules. `dry_run` only validates; otherwise an
/// existing replaceable directory is removed in one validation+removal pass.
fn check_existing_app_dir(app_dir: &Path, force: bool, dry_run: bool) -> Result<()> {
    if !app_dir.exists() {
        return Ok(());
    }
    if !force {
        bail!(
            "{} already exists; pass --force to replace an empty scaffold",
            app_dir.display()
        );
    }
    if dry_run {
        ensure_directory_is_replaceable(app_dir)?;
    } else {
        // `replace_directory` re-checks the listing itself, so files added
        // after validation are never removed (and the removal fails instead).
        replace_directory(app_dir)?;
    }
    Ok(())
}

/// Lightweight tag identifying each planned scaffold file so dry-run and
/// preview enumerate exact paths without allocating or formatting any
/// template file contents.
#[derive(Debug, Clone, Copy)]
enum TemplateFile {
    CargoToml,
    ScaffoldMetadata,
    Gitignore,
    Justfile,
    Readme,
    AppRs,
    LibRs,
    MainRs,
    XcodeProjectYml,
    SwiftAppDelegate,
    SwiftSceneDelegate,
    BridgingHeader,
    InfoPlist,
    EntitlementsPlist,
    PrivacyInfo,
    AndroidSettingsGradle,
    AndroidRootBuildGradle,
    AndroidGradleProperties,
    AndroidAppBuildGradle,
    AndroidManifest,
    AndroidStrings,
    AndroidStyles,
    AndroidJava(usize),
    PythonMobileManifest,
    PythonMobileGitignore,
    PythonMobileJustfile,
    PythonMobileReadme,
    PythonMobileAppPy,
    EmptyGitkeep,
    PythonXcodeProjectYml,
    PythonSwiftAppDelegate,
    PythonBridgingHeader,
    AppIconContentsJson,
    PythonAndroidAppBuildGradle,
    PythonAndroidManifest,
}

/// Compute every planned file path and its template tag without rendering any
/// file contents. Single source of truth for both `scaffold_app` and
/// `preview_scaffold`.
fn plan_scaffold_entries(
    names: &AppNames,
    app_dir: &Path,
    flags: &ScaffoldFlags,
) -> Vec<(PathBuf, TemplateFile)> {
    if flags.is_python_mobile() {
        return plan_python_mobile_entries(names, app_dir, flags);
    }

    let mut plan = Vec::with_capacity(28);
    plan.extend([
        (app_dir.join("Cargo.toml"), TemplateFile::CargoToml),
        (
            app_dir.join("gpui-scaffold.toml"),
            TemplateFile::ScaffoldMetadata,
        ),
        (app_dir.join(".gitignore"), TemplateFile::Gitignore),
        (app_dir.join("Justfile"), TemplateFile::Justfile),
        (app_dir.join("README.md"), TemplateFile::Readme),
        (app_dir.join("src/app.rs"), TemplateFile::AppRs),
        (app_dir.join("src/lib.rs"), TemplateFile::LibRs),
        (app_dir.join("src/main.rs"), TemplateFile::MainRs),
    ]);

    if !flags.no_ios {
        let ios_source = app_dir.join("ios").join(&names.ios_source_dir);
        plan.extend([
            (
                app_dir.join("ios/project.yml"),
                TemplateFile::XcodeProjectYml,
            ),
            (
                ios_source.join("AppDelegate.swift"),
                TemplateFile::SwiftAppDelegate,
            ),
            (
                ios_source.join("SceneDelegate.swift"),
                TemplateFile::SwiftSceneDelegate,
            ),
            (
                ios_source.join("BridgingHeader.h"),
                TemplateFile::BridgingHeader,
            ),
            (ios_source.join("Info.plist"), TemplateFile::InfoPlist),
            (
                ios_source.join("Entitlements.plist"),
                TemplateFile::EntitlementsPlist,
            ),
            (
                ios_source.join("PrivacyInfo.xcprivacy"),
                TemplateFile::PrivacyInfo,
            ),
        ]);
    }

    if !flags.no_android {
        plan.extend([
            (
                app_dir.join("android/gradle/settings.gradle.kts"),
                TemplateFile::AndroidSettingsGradle,
            ),
            (
                app_dir.join("android/gradle/build.gradle.kts"),
                TemplateFile::AndroidRootBuildGradle,
            ),
            (
                app_dir.join("android/gradle/gradle.properties"),
                TemplateFile::AndroidGradleProperties,
            ),
            (
                app_dir.join("android/gradle/app/build.gradle.kts"),
                TemplateFile::AndroidAppBuildGradle,
            ),
            (
                app_dir.join("android/gradle/app/src/main/AndroidManifest.xml"),
                TemplateFile::AndroidManifest,
            ),
            (
                app_dir.join("android/gradle/app/src/main/res/values/strings.xml"),
                TemplateFile::AndroidStrings,
            ),
            (
                app_dir.join("android/gradle/app/src/main/res/values/styles.xml"),
                TemplateFile::AndroidStyles,
            ),
        ]);
        let java_dir = app_dir.join("android/gradle/app/src/main/java/dev/gpui/mobile");
        plan.extend(
            GPUI_ANDROID_JAVA_FILES
                .iter()
                .enumerate()
                .map(|(index, file_name)| {
                    (java_dir.join(file_name), TemplateFile::AndroidJava(index))
                }),
        );
    }

    plan
}

/// Planned paths and template tags for a Python-authored mobile project:
/// tracked Python sources under `app/`, platform shells under `ios/` and
/// `android/gradle/`, and a `gpui-mobile.toml` manifest.
fn plan_python_mobile_entries(
    names: &AppNames,
    app_dir: &Path,
    flags: &ScaffoldFlags,
) -> Vec<(PathBuf, TemplateFile)> {
    let mut plan = Vec::with_capacity(29);
    plan.extend([
        (
            app_dir.join("gpui-mobile.toml"),
            TemplateFile::PythonMobileManifest,
        ),
        (
            app_dir.join("gpui-scaffold.toml"),
            TemplateFile::ScaffoldMetadata,
        ),
        (
            app_dir.join(".gitignore"),
            TemplateFile::PythonMobileGitignore,
        ),
        (app_dir.join("Justfile"), TemplateFile::PythonMobileJustfile),
        (app_dir.join("README.md"), TemplateFile::PythonMobileReadme),
        (
            app_dir.join("app/main_app.py"),
            TemplateFile::PythonMobileAppPy,
        ),
        (app_dir.join("app/.gitkeep"), TemplateFile::EmptyGitkeep),
    ]);

    if !flags.no_ios {
        let ios_source = app_dir.join("ios").join(&names.ios_source_dir);
        plan.extend([
            (
                app_dir.join("ios/project.yml"),
                TemplateFile::PythonXcodeProjectYml,
            ),
            (
                ios_source.join("AppDelegate.swift"),
                TemplateFile::PythonSwiftAppDelegate,
            ),
            (
                ios_source.join("SceneDelegate.swift"),
                TemplateFile::SwiftSceneDelegate,
            ),
            (
                ios_source.join("BridgingHeader.h"),
                TemplateFile::PythonBridgingHeader,
            ),
            (ios_source.join("Info.plist"), TemplateFile::InfoPlist),
            (
                ios_source.join("Entitlements.plist"),
                TemplateFile::EntitlementsPlist,
            ),
            (
                ios_source.join("PrivacyInfo.xcprivacy"),
                TemplateFile::PrivacyInfo,
            ),
            (
                ios_source.join("Assets.xcassets/AppIcon.appiconset/Contents.json"),
                TemplateFile::AppIconContentsJson,
            ),
        ]);
    }

    if !flags.no_android {
        plan.extend([
            (
                app_dir.join("android/gradle/settings.gradle.kts"),
                TemplateFile::AndroidSettingsGradle,
            ),
            (
                app_dir.join("android/gradle/build.gradle.kts"),
                TemplateFile::AndroidRootBuildGradle,
            ),
            (
                app_dir.join("android/gradle/gradle.properties"),
                TemplateFile::AndroidGradleProperties,
            ),
            (
                app_dir.join("android/gradle/app/build.gradle.kts"),
                TemplateFile::PythonAndroidAppBuildGradle,
            ),
            (
                app_dir.join("android/gradle/app/src/main/AndroidManifest.xml"),
                TemplateFile::PythonAndroidManifest,
            ),
            (
                app_dir.join("android/gradle/app/src/main/res/values/strings.xml"),
                TemplateFile::AndroidStrings,
            ),
            (
                app_dir.join("android/gradle/app/src/main/res/values/styles.xml"),
                TemplateFile::AndroidStyles,
            ),
            (
                app_dir.join("android/gradle/app/src/main/assets/.gitkeep"),
                TemplateFile::EmptyGitkeep,
            ),
        ]);
        let java_dir = app_dir.join("android/gradle/app/src/main/java/dev/gpui/mobile");
        plan.extend(
            GPUI_ANDROID_JAVA_FILES
                .iter()
                .enumerate()
                .map(|(index, file_name)| {
                    (java_dir.join(file_name), TemplateFile::AndroidJava(index))
                }),
        );
    }

    plan
}

/// Renders one planned template file on demand when actually writing a scaffold.
#[allow(clippy::unnecessary_wraps)]
fn render_template_file<'a>(
    template: TemplateFile,
    names: &AppNames,
    flags: &ScaffoldFlags,
    toolkit_relative: &Path,
    dependencies: Option<&DependencyPaths>,
    #[cfg(not(feature = "mobile"))] java_sources: Option<&'a [(&'static str, String)]>,
) -> Result<Cow<'a, str>> {
    let contents = match template {
        TemplateFile::CargoToml => Cow::Owned(cargo_toml_with_base(
            names,
            dependencies.context("native scaffold must compute dependency paths")?,
            flags,
            toolkit_relative,
        )),
        TemplateFile::ScaffoldMetadata => Cow::Owned(scaffold_metadata(names, flags)),
        TemplateFile::Gitignore => Cow::Borrowed(SCAFFOLD_GITIGNORE),
        TemplateFile::Justfile => Cow::Owned(justfile(names, flags)),
        TemplateFile::Readme => Cow::Owned(readme(names, flags)),
        TemplateFile::AppRs => Cow::Owned(app_rs(names)),
        TemplateFile::LibRs => Cow::Owned(lib_rs(names, flags)),
        TemplateFile::MainRs => Cow::Owned(main_rs(names)),
        TemplateFile::XcodeProjectYml => Cow::Owned(xcode_project_yml(names)),
        TemplateFile::SwiftAppDelegate => Cow::Owned(swift_app_delegate(names)),
        TemplateFile::SwiftSceneDelegate => Cow::Owned(swift_scene_delegate()),
        TemplateFile::BridgingHeader => Cow::Owned(bridging_header(names)),
        TemplateFile::InfoPlist => Cow::Owned(info_plist(names)),
        TemplateFile::EntitlementsPlist => Cow::Owned(entitlements_plist()),
        TemplateFile::PrivacyInfo => Cow::Owned(privacy_info()),
        TemplateFile::AndroidSettingsGradle => Cow::Owned(android_settings_gradle(names)),
        TemplateFile::AndroidRootBuildGradle => Cow::Owned(android_root_build_gradle()),
        TemplateFile::AndroidGradleProperties => Cow::Owned(android_gradle_properties()),
        TemplateFile::AndroidAppBuildGradle => Cow::Owned(android_app_build_gradle(names)),
        TemplateFile::AndroidManifest => Cow::Owned(android_manifest()),
        TemplateFile::AndroidStrings => Cow::Owned(android_strings(names)),
        TemplateFile::AndroidStyles => Cow::Owned(android_styles()),
        TemplateFile::AndroidJava(index) => {
            #[cfg(feature = "mobile")]
            {
                Cow::Borrowed(GPUI_ANDROID_JAVA_EMBEDDED[index])
            }
            #[cfg(not(feature = "mobile"))]
            {
                let sources = java_sources
                    .context("android sources must be loaded when the android host is generated")?;
                Cow::Borrowed(sources[index].1.as_str())
            }
        }
        TemplateFile::PythonMobileManifest => {
            Cow::Owned(python_mobile_manifest(names, toolkit_relative))
        }
        TemplateFile::PythonMobileGitignore => Cow::Borrowed(PYTHON_MOBILE_GITIGNORE),
        TemplateFile::PythonMobileJustfile => {
            Cow::Owned(python_mobile_justfile(names, flags, toolkit_relative))
        }
        TemplateFile::PythonMobileReadme => Cow::Owned(python_mobile_readme(names, flags)),
        TemplateFile::PythonMobileAppPy => Cow::Owned(python_mobile_app_py(names)),
        TemplateFile::EmptyGitkeep => Cow::Borrowed(""),
        TemplateFile::PythonXcodeProjectYml => Cow::Owned(python_xcode_project_yml(names)),
        TemplateFile::PythonSwiftAppDelegate => Cow::Owned(python_swift_app_delegate()),
        TemplateFile::PythonBridgingHeader => Cow::Owned(python_bridging_header(names)),
        TemplateFile::AppIconContentsJson => Cow::Owned(app_icon_contents_json()),
        TemplateFile::PythonAndroidAppBuildGradle => {
            Cow::Owned(python_android_app_build_gradle(names))
        }
        TemplateFile::PythonAndroidManifest => Cow::Owned(python_android_manifest()),
    };
    Ok(contents)
}

fn python_mobile_manifest(names: &AppNames, toolkit_relative: &Path) -> String {
    format!(
        r#"# GPUI mobile app manifest: identity for store builds and the
# toolkit checkout the Just recipes build the native hosts from.
[app]
name = "{directory_name}"
title = "{title}"
version = "0.1.0"
bundle_identifier = "{bundle_identifier}"
entry = "main_app.py"

[python]
version = "3.15.2"
# Pure-Python dependencies ship as plain modules/packages inside app/
# next to main_app.py; there is no on-device package installation.

[toolkit]
# Path of the gpui-toolkit checkout, relative to this project.
# The GPUI_TOOLKIT_ROOT environment variable wins when set.
root = "{toolkit_root}"
"#,
        directory_name = toml_string(&names.directory_name),
        title = toml_string(&names.title),
        bundle_identifier = toml_string(&names.bundle_identifier),
        toolkit_root = cargo_path(toolkit_relative),
    )
}

fn python_mobile_app_py(names: &AppNames) -> String {
    format!(
        r#""""{title} — a GPUI app declared in Python, rendered natively.

Edit this file (and add pure-Python modules next to it), then rebuild
with `just ios-sim` or `just android-apk`. The same app also runs on the
desktop through the installed gpui-toolkit wheel.
"""

from gpui_toolkit import App, Event, SessionContext, section, ui


class CounterApp(App):
    def __init__(self) -> None:
        super().__init__(
            title="{title}",
            sections=[
                section(
                    "main",
                    "Main",
                    ui.vstack(
                        [
                            ui.section_header(
                                "Hello from Python",
                                "Declared in Python, rendered natively on mobile.",
                            ),
                            ui.metric("Clicks", 0, id="clicks"),
                            ui.button("Click me", id="counter-button", action="increment"),
                        ]
                    ),
                )
            ],
        )
        self.clicks = 0

    def on_action(self, event: Event, context: SessionContext) -> None:
        if event.action == "increment":
            self.clicks += 1
            context.patch(
                [{{"op": "set", "id": "clicks", "property": "value", "value": str(self.clicks)}}],
                request_id=event.id,
            )


def build_app() -> CounterApp:
    return CounterApp()


if __name__ == "__main__":
    build_app().run()
"#,
        title = rust_string(&names.title),
    )
}

fn python_mobile_justfile(
    names: &AppNames,
    flags: &ScaffoldFlags,
    toolkit_relative: &Path,
) -> String {
    let toolkit = toolkit_relative.to_string_lossy().replace('\\', "/");
    let mut out = format!(
        r#"toolkit := env_var_or_default("GPUI_TOOLKIT_ROOT", "{toolkit}")
mobile := toolkit + "/crates/gpui-python-runtime/mobile"
pythonpath := toolkit + "/crates/gpui-python-runtime/python"
export ANDROID_HOME := env_var_or_default("ANDROID_HOME", env_var_or_default("ANDROID_SDK_ROOT", ""))
export JAVA_HOME := env_var_or_default("JAVA_HOME", "")
# App version comes from gpui-mobile.toml (single source for both stores).
version := `python3 -c "import tomllib; print(tomllib.load(open('gpui-mobile.toml', 'rb'))['app']['version'])"`
export GPUI_VERSION_NAME := version

default:
	just --list

# Validate the Python app declarations on the desktop: dump the app IR,
# then run it through the native host's validate-only handshake.
preflight:
	mkdir -p build
	GPUI_TOOLKIT_DUMP_IR=1 PYTHONPATH={{{{pythonpath}}}}:app python3 app/main_app.py > build/preflight-ir.json
	GPUI_TOOLKIT_VALIDATE_ONLY=1 cargo run --manifest-path {{{{toolkit}}}}/Cargo.toml -p gpui-python-runtime --features showcase --bin gpui-python-host -- app/main_app.py

"#
    );

    if !flags.no_ios {
        out.push_str(&format!(
            r#"# Stage Python resources and build the Rust iOS host (simulator).
ios-rust-sim:
	{{{{mobile}}}}/ios/build-rust.sh ios app

# Stage Python resources and build the Rust iOS host (device).
ios-rust:
	PLATFORM_NAME=iphoneos {{{{mobile}}}}/ios/build-rust.sh ios app

# Generate the Xcode project used by the iOS recipes.
ios-xcodegen:
	cd ios && XCODEGEN_BIN="$(command -v xcodegen || true)"; if [ -z "$XCODEGEN_BIN" ]; then echo "error: xcodegen not found on PATH" >&2; exit 1; fi; "$XCODEGEN_BIN" generate

# Build the full iOS simulator app with Xcode.
ios-sim: ios-rust-sim ios-xcodegen
	cd ios && xcodebuild -project {xcode_target_name}.xcodeproj -scheme {xcode_target_name} -configuration Release -sdk iphonesimulator -arch arm64 SYMROOT=build -derivedDataPath build/DerivedData build

# Build the full iOS device app with Xcode. Set IOS_DEVELOPMENT_TEAM and
# IOS_SIGN_IDENTITY when building for a physical device.
ios: ios-rust ios-xcodegen
	cd ios && xcodebuild -project {xcode_target_name}.xcodeproj -scheme {xcode_target_name} -configuration Release -sdk iphoneos -arch arm64 SYMROOT=build -derivedDataPath build/DerivedData CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="${{IOS_DEVELOPMENT_TEAM:-}}" CODE_SIGN_IDENTITY="${{IOS_SIGN_IDENTITY:-Apple Development}}" build

alias ios-device := ios

"#,
            xcode_target_name = names.xcode_target_name,
        ));
    }

    if !flags.no_android {
        out.push_str(
            r"# Build a debug APK (stages Python resources and the Rust host first).
# Requires ANDROID_HOME/ANDROID_NDK_HOME; see gpui-mobile.toml.
android-apk:
	{{mobile}}/android/scripts/build-apk.sh android app

# Build a release AAB on top of the same staging pipeline.
# Signing comes from the GPUI_ANDROID_* env vars when set.
android-aab:
	{{mobile}}/android/scripts/build-apk.sh android app
	cd android/gradle && gradle :app:bundleRelease -PgpuiVersionName={{version}}

# Validate the generated Android Gradle host without requiring a device.
android-gradle-check:
	cd android/gradle && gradle :app:assembleDebug --dry-run

alias android := android-apk
",
        );
    }

    out
}

fn python_mobile_readme(names: &AppNames, flags: &ScaffoldFlags) -> String {
    let mut out = format!(
        "# {title}\n\nA GPUI app declared in Python (`app/main_app.py`), rendered natively on\nmobile by the toolkit's embedded-CPython hosts. Edit the Python sources\nunder `app/` — pure-Python dependencies are plain modules placed next to\n`main_app.py` — then rebuild:\n\n```sh\njust preflight   # validate declarations on the desktop first\n",
        title = names.title,
    );
    if !flags.no_ios {
        out.push_str("just ios-sim     # iOS simulator app\njust ios         # iOS device app\n");
    }
    if !flags.no_android {
        out.push_str(
            "just android-apk # Android debug APK\njust android-aab # Android release bundle\n",
        );
    }
    out.push_str(
        "```\n\nApp identity, entry point, and the toolkit checkout path live in\n`gpui-mobile.toml`. The same Python app also runs on the desktop\nthrough the installed `gpui-toolkit` wheel (`python3 app/main_app.py`).\n",
    );
    out
}

fn python_xcode_project_yml(names: &AppNames) -> String {
    format!(
        r#"name: {xcode_target_name}
options:
  bundleIdPrefix: com.example
  deploymentTarget:
    iOS: "15.0"
  xcodeVersion: "15.0"

settings:
  base:
    SWIFT_OBJC_BRIDGING_HEADER: {ios_source_dir}/BridgingHeader.h
    # Only build for arm64 (our Rust lib is arm64-only)
    EXCLUDED_ARCHS[sdk=iphonesimulator*]: x86_64

targets:
  {xcode_target_name}:
    type: application
    platform: iOS
    sources:
      - {ios_source_dir}
      # Folder reference: staged Python app + gpui_toolkit package land in
      # the bundle as `app/` (see the toolkit's stage-ios-resources.sh).
      - path: app
        type: folder
        buildPhase: resources
    dependencies:
      - framework: vendor/Python.xcframework
        embed: true
    postBuildScripts:
      # Install the CPython stdlib into the bundle and convert every C
      # extension (.so, including gpui_toolkit._native) into a signed
      # framework iOS can load. Provided by the XCframework itself.
      - name: Install Python
        script: |
          set -e
          source $PROJECT_DIR/vendor/Python.xcframework/build/utils.sh
          install_python vendor/Python.xcframework app
          PYLIB="$CODESIGNING_FOLDER_PATH/python/lib/python3.15"
          rm -rf "$PYLIB/test" "$PYLIB/idlelib" "$PYLIB/turtledemo" "$PYLIB/ensurepip/_bundled"
          find "$CODESIGNING_FOLDER_PATH/python" -type d -name __pycache__ -prune -exec rm -rf {{}} +
    settings:
      base:
        PRODUCT_BUNDLE_IDENTIFIER: {bundle_identifier}
        INFOPLIST_FILE: {ios_source_dir}/Info.plist
        CODE_SIGN_ENTITLEMENTS: {ios_source_dir}/Entitlements.plist
        MARKETING_VERSION: "0.1.0"
        CURRENT_PROJECT_VERSION: "1"
        ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon
        SWIFT_VERSION: "5.10"
        LIBRARY_SEARCH_PATHS:
          - "$(PROJECT_DIR)/lib"
        LD_RUNPATH_SEARCH_PATHS: "@executable_path/Frameworks"
        ENABLE_USER_SCRIPT_SANDBOXING: false
        DEAD_CODE_STRIPPING: false
        OTHER_LDFLAGS:
          - "-L$(PROJECT_DIR)/lib"
          - "-force_load"
          - "$(PROJECT_DIR)/lib/libpython_mobile_ios.a"
          - "-framework Python"
          - "-framework Metal"
          - "-framework MetalKit"
          - "-framework QuartzCore"
          - "-framework CoreText"
          - "-framework CoreGraphics"
          - "-framework CoreFoundation"
          - "-framework UIKit"
          - "-framework Foundation"
          - "-lc++"
"#,
        xcode_target_name = names.xcode_target_name,
        ios_source_dir = names.ios_source_dir,
        bundle_identifier = names.bundle_identifier,
    )
}

/// Scene delegate shared by the Rust and Python iOS hosts. Required
/// from iOS/tvOS 27: without a scene manifest + delegate the app traps
/// at launch. The first scene to connect claims the GPUI window.
fn swift_scene_delegate() -> String {
    r"import UIKit

/// Scene entry point (required from iOS/tvOS 27). The first scene to
/// connect claims the single GPUI window; gpui-ios logs and ignores
/// later scenes until the primary disconnects.
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        gpui_ios_scene_will_connect(
            UnsafeMutableRawPointer(Unmanaged.passUnretained(scene).toOpaque()))
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        gpui_ios_scene_did_disconnect(
            UnsafeMutableRawPointer(Unmanaged.passUnretained(scene).toOpaque()))
    }

    // Scene life cycle replaces the app-delegate foreground/background
    // callbacks, so forward scene state to the GPUI window from here.
    func sceneWillEnterForeground(_ scene: UIScene) {
        gpui_ios_lifecycle_forwarding_will_enter_foreground(gpui_ios_get_window())
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        gpui_ios_lifecycle_forwarding_did_become_active(gpui_ios_get_window())
    }

    func sceneWillResignActive(_ scene: UIScene) {
        gpui_ios_lifecycle_forwarding_will_resign_active(gpui_ios_get_window())
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        gpui_ios_lifecycle_forwarding_did_enter_background(gpui_ios_get_window())
    }
}
"
    .to_owned()
}

fn python_swift_app_delegate() -> String {
    r"import UIKit

@main
class AppDelegate: UIResponder, UIApplicationDelegate {

    var window: UIWindow?
    private var displayLink: CADisplayLink?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        // Launch the embedded-Python GPUI app. The Rust entry registers
        // GPUI's app callback and points CPython at the bundled home.
        python_mobile_ios_start()

        displayLink = CADisplayLink(target: self, selector: #selector(renderFrame))
        displayLink?.add(to: .main, forMode: .common)

        return true
    }

    @objc private func renderFrame() {
        gpui_ios_request_current_frame()
    }

    // MARK: - Lifecycle forwarding

    func applicationWillEnterForeground(_ application: UIApplication) {
        gpui_ios_will_enter_foreground(nil)
    }

    func applicationDidBecomeActive(_ application: UIApplication) {
        gpui_ios_did_become_active(nil)
    }

    func applicationWillResignActive(_ application: UIApplication) {
        gpui_ios_will_resign_active(nil)
    }

    func applicationDidEnterBackground(_ application: UIApplication) {
        gpui_ios_did_enter_background(nil)
    }

    func applicationWillTerminate(_ application: UIApplication) {
        gpui_ios_will_terminate(nil)
    }
}
"
    .to_owned()
}

fn python_bridging_header(names: &AppNames) -> String {
    format!(
        r"#ifndef {header_guard}
#define {header_guard}

#include <stdbool.h>

// Initialize and run the embedded-Python GPUI app
void python_mobile_ios_start(void);

// Frame rendering — call from CADisplayLink
void gpui_ios_request_current_frame(void);

// Active GPUI window pointer
void *gpui_ios_get_window(void);

// Scene life cycle (UISceneDelegate)
void gpui_ios_scene_will_connect(void *scene_ptr);
void gpui_ios_scene_did_disconnect(void *scene_ptr);
void gpui_ios_lifecycle_forwarding_will_enter_foreground(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_become_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_will_resign_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_enter_background(void *window_ptr);

// Lifecycle
void gpui_ios_will_enter_foreground(void *app_ptr);
void gpui_ios_did_become_active(void *app_ptr);
void gpui_ios_will_resign_active(void *app_ptr);
void gpui_ios_did_enter_background(void *app_ptr);
void gpui_ios_will_terminate(void *app_ptr);

#endif
",
        header_guard = format!(
            "{}_BRIDGING_HEADER_H",
            names.library_name.to_ascii_uppercase()
        ),
    )
}

fn python_android_app_build_gradle(names: &AppNames) -> String {
    format!(
        r#"plugins {{
    id("com.android.application")
}}

// Release signing is env-driven so no secrets live in the project:
//   GPUI_ANDROID_KEYSTORE / _KEYSTORE_PASSWORD / _KEY_ALIAS / _KEY_PASSWORD
// Without them, release builds stay unsigned (CI and local checks).
val gpuiKeystore: String? = System.getenv("GPUI_ANDROID_KEYSTORE")

android {{
    namespace = "{application_id}"
    compileSdk = 36

    defaultConfig {{
        applicationId = "{application_id}"
        minSdk = 26
        targetSdk = 36
        versionCode = (providers.gradleProperty("gpuiVersionCode").orNull ?: "1").toInt()
        versionName = providers.gradleProperty("gpuiVersionName").orNull ?: "0.1.0"

        ndk {{
            abiFilters += listOf("arm64-v8a")
        }}

        manifestPlaceholders["nativeLibraryName"] = "python_mobile_android"
    }}

    signingConfigs {{
        if (gpuiKeystore != null) {{
            create("release-env") {{
                storeFile = file(gpuiKeystore)
                storePassword = System.getenv("GPUI_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("GPUI_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("GPUI_ANDROID_KEY_PASSWORD")
            }}
        }}
    }}

    buildTypes {{
        debug {{
            isDebuggable = true
            isJniDebuggable = true
        }}
        release {{
            isMinifyEnabled = false
            if (gpuiKeystore != null) {{
                signingConfig = signingConfigs.getByName("release-env")
            }}
        }}
    }}

    androidResources {{
        // The staged CPython tree is fully controlled by the toolkit's
        // stage-android-resources.sh; AGP's default ignore pattern would
        // silently drop stdlib dirs like `_pyrepl/` and `__phello__/`.
        ignoreAssetsPattern = ""
    }}

    sourceSets {{
        getByName("main") {{
            jniLibs.srcDirs("src/main/jniLibs")
        }}
    }}

    packaging {{
        jniLibs {{
            keepDebugSymbols += listOf("*/arm64-v8a/libpython_mobile_android.so")
        }}
    }}
}}
"#,
        application_id = toml_string(&names.bundle_identifier),
    )
}

/// Record `dir` and every ancestor down to `stop_at` as already created so
/// subsequent file writes skip redundant `create_dir_all` syscalls.
fn record_created_ancestors(dir: &Path, stop_at: &Path, created: &mut HashSet<PathBuf>) {
    let mut current = Some(dir);
    while let Some(path) = current {
        if !created.insert(path.to_path_buf()) || path == stop_at {
            break;
        }
        current = path.parent();
    }
}

/// Create the scaffold directory tree (parents of every planned file plus the
/// empty `ios/lib` and JNI staging directories the Just recipes expect) and
/// return the set of already-created directories to deduplicate later writes.
fn create_scaffold_directories(
    app_dir: &Path,
    names: &AppNames,
    flags: &ScaffoldFlags,
) -> Result<HashSet<PathBuf>> {
    let mut created = HashSet::new();
    let create_and_record =
        |dir: PathBuf, label: &Path, created: &mut HashSet<PathBuf>| -> Result<()> {
            fs::create_dir_all(&dir)
                .with_context(|| format!("failed to create {}", label.display()))?;
            record_created_ancestors(&dir, app_dir, created);
            Ok(())
        };

    if flags.is_python_mobile() {
        create_and_record(app_dir.join("app"), app_dir, &mut created)?;
    } else {
        create_and_record(app_dir.join("src"), app_dir, &mut created)?;
    }
    if !flags.no_ios {
        let ios_label = app_dir.join("ios");
        create_and_record(
            ios_label.join(&names.ios_source_dir),
            &ios_label,
            &mut created,
        )?;
        create_and_record(app_dir.join("ios/lib"), &ios_label, &mut created)?;
        if flags.is_python_mobile() {
            // Staged bundle resources land here at build time; xcodegen
            // needs the folder-reference path to exist when generating.
            create_and_record(app_dir.join("ios/app"), &ios_label, &mut created)?;
        }
    }
    if !flags.no_android {
        let android_label = app_dir.join("android");
        for dir in [
            "android/gradle/app/src/main/res/values",
            "android/gradle/app/src/main/java/dev/gpui/mobile",
            "android/gradle/app/src/main/jniLibs/arm64-v8a",
        ] {
            create_and_record(app_dir.join(dir), &android_label, &mut created)?;
        }
    }
    Ok(created)
}

/// Derive toolkit and shared fork dependency paths relative to the scaffold.
#[cfg(test)]
fn toolkit_dependency_paths(app_dir: &Path, toolkit_root: &Path) -> DependencyPaths {
    toolkit_dependency_paths_from_base(&relative_path(app_dir, toolkit_root))
}

/// Derive toolkit dependency paths from a precomputed `relative_path(app_dir, toolkit_root)`.
fn toolkit_dependency_paths_from_base(base: &Path) -> DependencyPaths {
    // Joining onto "." would produce "./crates/..." while the direct walk
    // produces "crates/..."; normalize so both spellings agree exactly.
    let join = |sub: &str| {
        if base == Path::new(".") {
            PathBuf::from(sub)
        } else {
            base.join(sub)
        }
    };
    DependencyPaths {
        miniapp: join("crates/gpui-miniapp"),
        ui_kit: join("crates/gpui-ui-kit"),
        ios: join("crates/gpui-ios"),
        android: join("crates/gpui-android"),
    }
}

/// Android Java host sources: embedded at compile time with the default
/// `mobile` feature, otherwise read from the surrounding toolkit checkout so
/// lean binaries pay no size cost.
// The `Result` mirrors the non-`mobile` implementation (which reads from
// disk) so the shared call site keeps a single `?`-based shape.
#[allow(clippy::unnecessary_wraps)]
#[cfg(all(feature = "mobile", test))]
fn android_java_sources(_toolkit_root: &Path) -> Result<Vec<(&'static str, String)>> {
    Ok(GPUI_ANDROID_JAVA_FILES
        .iter()
        .copied()
        .zip(
            GPUI_ANDROID_JAVA_EMBEDDED
                .iter()
                .map(|source| (*source).to_owned()),
        )
        .collect())
}

/// Validate that all Android Java host sources exist in `toolkit_root` without
/// reading their contents (used by dry-run and preview when `mobile` is off).
#[cfg(not(feature = "mobile"))]
fn validate_android_java_sources_exist(toolkit_root: &Path) -> Result<()> {
    let java_dir = toolkit_root.join(GPUI_ANDROID_JAVA_DIR);
    for file_name in GPUI_ANDROID_JAVA_FILES {
        let path = java_dir.join(file_name);
        if !path.is_file() {
            bail!("missing Android Java source {}", path.display());
        }
    }
    Ok(())
}

/// Android Java host sources: embedded at compile time with the default
/// `mobile` feature, otherwise read from the surrounding toolkit checkout so
/// lean binaries pay no size cost.
#[cfg(not(feature = "mobile"))]
fn android_java_sources(toolkit_root: &Path) -> Result<Vec<(&'static str, String)>> {
    GPUI_ANDROID_JAVA_FILES
        .iter()
        .copied()
        .map(|file_name| {
            let path = toolkit_root.join(GPUI_ANDROID_JAVA_DIR).join(file_name);
            let contents = fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok((file_name, contents))
        })
        .collect()
}

fn ensure_directory_is_replaceable(path: &Path) -> Result<()> {
    replaceable_directory_entries(path).map(|_| ())
}

fn replace_directory(path: &Path) -> Result<()> {
    for entry in replaceable_directory_entries(path)? {
        fs::remove_file(&entry).with_context(|| format!("failed to remove {}", entry.display()))?;
    }
    fs::remove_dir(path).with_context(|| {
        format!(
            "failed to remove {}; it may have changed while scaffolding",
            path.display()
        )
    })
}

fn replaceable_directory_entries(path: &Path) -> Result<Vec<PathBuf>> {
    if !path.is_dir() {
        bail!("{} exists and is not a directory", path.display());
    }

    let mut ignored_entries = Vec::new();
    for entry in fs::read_dir(path).with_context(|| format!("failed to read {}", path.display()))? {
        let entry = entry?;
        let entry_path = entry.path();
        if is_ignored_system_entry(&entry_path) {
            ignored_entries.push(entry_path);
        } else {
            bail!("{} is not empty; refusing to replace it", path.display());
        }
    }

    Ok(ignored_entries)
}

fn is_ignored_system_entry(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(".DS_Store" | "Thumbs.db" | "desktop.ini")
    )
}

/// Write a scaffold file atomically into `parent`, deduplicating parent
/// directory creation via `created_dirs` and skipping redundant per-file
/// `fsync` calls during local scaffolding.
fn write_file_with_dirs(
    path: &Path,
    contents: &str,
    created_dirs: &mut HashSet<PathBuf>,
) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !created_dirs.contains(parent) {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
        created_dirs.insert(parent.to_path_buf());
    }
    write_file_atomic_in_dir(parent, path, contents)
}

/// Write a scaffold file atomically: the contents land in a same-directory
/// temporary file that is then renamed over the destination, so readers never
/// observe a half-written file.
#[cfg(test)]
fn write_file(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    write_file_atomic_in_dir(parent, path, contents)
}

fn write_file_atomic_in_dir(parent: &Path, path: &Path, contents: &str) -> Result<()> {
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temporary file next to {}", path.display()))?;
    temporary
        .write_all(contents.as_bytes())
        .with_context(|| format!("failed to write temporary file for {}", path.display()))?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

fn toolkit_root() -> Result<PathBuf> {
    let configured_root = std::env::var_os(TOOLKIT_ROOT_ENV).map(PathBuf::from);
    let executable = std::env::current_exe().ok();
    toolkit_root_from(configured_root.as_deref(), executable.as_deref())
}

fn toolkit_root_from(configured_root: Option<&Path>, executable: Option<&Path>) -> Result<PathBuf> {
    if let Some(root) = configured_root {
        return canonical_toolkit_root(root).with_context(|| {
            format!(
                "{TOOLKIT_ROOT_ENV} must point to a gpui-toolkit workspace root (got {})",
                root.display()
            )
        });
    }

    if let Some(root) = executable.and_then(discover_toolkit_root) {
        return Ok(root);
    }

    bail!(
        "could not locate the gpui-toolkit workspace from the running executable; set {TOOLKIT_ROOT_ENV} to its root"
    )
}

fn discover_toolkit_root(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find_map(|ancestor| canonical_toolkit_root(ancestor).ok())
}

fn canonical_toolkit_root(path: &Path) -> Result<PathBuf> {
    let root = path
        .canonicalize()
        .with_context(|| format!("failed to canonicalize {}", path.display()))?;
    if root.join("crates/gpui-scaffolder").is_dir() && root.join("crates/gpui-miniapp").is_dir() {
        Ok(root)
    } else {
        bail!("{} is not a gpui-toolkit workspace root", root.display())
    }
}

impl AppNames {
    fn new(name: &str) -> Result<Self> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            bail!("app name cannot be empty");
        }
        if !trimmed.is_ascii() {
            bail!("app name must contain only ASCII characters");
        }
        validate_directory_name(trimmed)?;

        let package_name = package_name(trimmed);
        let library_name = package_name.replace('-', "_");
        let ffi_start_symbol = format!("{library_name}_ios_start");
        let xcode_target_name = pascal_case(&package_name);
        let ios_source_dir = format!("{xcode_target_name}App");
        let bundle_identifier = format!("com.example.{}", separated_identifier(&package_name, '.'));
        let title = title_case(trimmed);
        let view_name = format!("{xcode_target_name}View");

        Ok(Self {
            directory_name: trimmed.to_owned(),
            package_name,
            library_name,
            ffi_start_symbol,
            xcode_target_name,
            ios_source_dir,
            bundle_identifier,
            title,
            view_name,
        })
    }
}

fn validate_directory_name(name: &str) -> Result<()> {
    let path = Path::new(name);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("app name must be a single directory name"),
    }
}

fn package_name(name: &str) -> String {
    let mut package = separated_identifier(name, '-').to_ascii_lowercase();
    if package.is_empty() {
        package.push_str("gpui-app");
    }

    if !package
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
    {
        package.insert_str(0, "app-");
    }

    package
}

fn pascal_case(name: &str) -> String {
    let mut out = String::new();
    for part in name.split(|ch: char| !ch.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }

        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars.map(|ch| ch.to_ascii_lowercase()));
        }
    }

    if out.is_empty() || !out.as_bytes()[0].is_ascii_alphabetic() {
        out.insert_str(0, "App");
    }

    out
}

fn title_case(name: &str) -> String {
    let mut out = String::new();
    let mut first_word = true;
    for part in name.split(|ch: char| ch == '-' || ch == '_' || ch.is_whitespace()) {
        if part.is_empty() {
            continue;
        }

        if !first_word {
            out.push(' ');
        }
        first_word = false;

        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }

    if out.is_empty() { name.to_owned() } else { out }
}

fn separated_identifier(name: &str, separator: char) -> String {
    let mut out = String::new();
    let mut needs_separator = false;

    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if needs_separator && !out.is_empty() {
                out.push(separator);
            }
            out.push(ch);
            needs_separator = false;
        } else {
            needs_separator = true;
        }
    }

    out.trim_matches(separator).to_owned()
}

fn relative_path(from_dir: &Path, to_path: &Path) -> PathBuf {
    let from_components = normal_components(from_dir);
    let to_components = normal_components(to_path);
    let common_len = from_components
        .iter()
        .zip(&to_components)
        .take_while(|(left, right)| left == right)
        .count();

    if common_len == 0 {
        return to_path.to_path_buf();
    }

    let mut path = PathBuf::new();
    for _ in common_len..from_components.len() {
        path.push("..");
    }
    for component in &to_components[common_len..] {
        path.push(component);
    }

    if path.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        path
    }
}

fn normal_components(path: &Path) -> Vec<OsString> {
    path.components()
        .filter_map(|component| match component {
            Component::Prefix(prefix) => Some(prefix.as_os_str().to_os_string()),
            Component::RootDir => Some(OsString::from(std::path::MAIN_SEPARATOR.to_string())),
            Component::Normal(part) => Some(part.to_os_string()),
            Component::CurDir | Component::ParentDir => None,
        })
        .collect()
}

fn cargo_path(path: &Path) -> String {
    toml_string(&path.to_string_lossy().replace('\\', "/"))
}

fn toml_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\u{0008}' => escaped.push_str("\\b"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\u{000C}' => escaped.push_str("\\f"),
            '\r' => escaped.push_str("\\r"),
            character if character <= '\u{001F}' || character == '\u{007F}' => {
                escaped.push_str(&format!("\\u{:04X}", character as u32));
            }
            character => escaped.push(character),
        }
    }
    escaped
}

fn rust_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
fn cargo_toml(
    names: &AppNames,
    dependencies: &DependencyPaths,
    flags: &ScaffoldFlags,
    app_dir: &Path,
    toolkit_root: &Path,
) -> String {
    let toolkit_relative = relative_path(app_dir, toolkit_root);
    cargo_toml_with_base(names, dependencies, flags, &toolkit_relative)
}

fn cargo_toml_with_base(
    names: &AppNames,
    dependencies: &DependencyPaths,
    flags: &ScaffoldFlags,
    toolkit_relative: &Path,
) -> String {
    let mut manifest = format!(
        r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2024"
rust-version = "{rust_version}"

[lib]
name = "{library_name}"
crate-type = ["rlib", "staticlib", "cdylib"]

[workspace]
resolver = "3"

[dependencies]
gpui = {{ package = "{gpui_package}", git = "{gpui_git}", version = "{gpui_version}", rev = "{gpui_rev}", default-features = false }}
gpui-miniapp = {{ path = "{miniapp_path}" }}
gpui-ui-kit = {{ path = "{ui_kit_path}" }}
# The GPUI graph (parking_lot_core 0.10) requires libc >= 0.2.191; a
# fresh scaffold has no lockfile yet, so state the floor explicitly.
libc = "0.2.191"
"#,
        package_name = toml_string(&names.package_name),
        rust_version = RUST_VERSION,
        library_name = toml_string(&names.library_name),
        gpui_version = GPUI_VERSION,
        gpui_package = GPUI_PACKAGE,
        gpui_git = GPUI_GIT,
        gpui_rev = GPUI_REV,
        miniapp_path = cargo_path(&dependencies.miniapp),
        ui_kit_path = cargo_path(&dependencies.ui_kit),
    );

    if !flags.no_ios {
        let _ = write!(
            manifest,
            r#"
[target.'cfg(any(target_os = "ios", target_os = "tvos"))'.dependencies]
gpui-ios = {{ path = "{ios_path}" }}
"#,
            ios_path = cargo_path(&dependencies.ios),
        );
    }

    if !flags.no_android {
        let _ = write!(
            manifest,
            r#"
[target.'cfg(target_os = "android")'.dependencies]
android-activity = {{ version = "0.6", features = ["native-activity"] }}
android_logger = "0.15"
gpui-android = {{ path = "{android_path}" }}
log = "0.4"
"#,
            android_path = cargo_path(&dependencies.android),
        );
    }

    // Patch every toolkit crate this app can reach to the same checkout as
    // its direct path dependencies, and emit the workspace `block` patch so
    // `cocoa` never resolves the uninhabited Objective-C block static from
    // crates.io. Without toolkit path patches, Cargo resolves version-only
    // transitive edges (e.g. gpui-design) from crates.io next to the path
    // copies, and shared traits/types exist twice.
    manifest.push_str(
        "\n# Keep every toolkit crate on this checkout; see gpui-scaffolder.\n[patch.crates-io]\n",
    );
    let _ = writeln!(
        manifest,
        "block = {{ git = \"{git}\", rev = \"{BLOCK_PATCH_REV}\" }}",
        git = toml_string(GPUI_GIT),
    );
    let is_cur_dir = toolkit_relative == Path::new(".");
    let base_prefix = if is_cur_dir {
        String::new()
    } else {
        cargo_path(toolkit_relative)
    };
    let trailing_slash = base_prefix.ends_with('/');
    for (package, crate_dir) in TOOLKIT_PATCH_CRATES {
        if (flags.no_ios && *package == "gpui-ios")
            || (flags.no_android && *package == "gpui-android")
        {
            continue;
        }
        if is_cur_dir {
            let _ = writeln!(manifest, "{package} = {{ path = \"{crate_dir}\" }}");
        } else if trailing_slash {
            let _ = writeln!(
                manifest,
                "{package} = {{ path = \"{base_prefix}{crate_dir}\" }}"
            );
        } else {
            let _ = writeln!(
                manifest,
                "{package} = {{ path = \"{base_prefix}/{crate_dir}\" }}"
            );
        }
    }
    manifest
}

fn scaffold_metadata(names: &AppNames, flags: &ScaffoldFlags) -> String {
    format!(
        r#"[scaffold]
generator = "gpui-scaffolder"
generator_version = "{generator_version}"
template_version = "{template_version}"
template = "{template}"
no_ios = {no_ios}
no_android = {no_android}
package_name = "{package_name}"
title = "{title}"
gpui_version = "{gpui_version}"
gpui_package = "{gpui_package}"
gpui_git = "{gpui_git}"
gpui_rev = "{gpui_rev}"
"#,
        generator_version = env!("CARGO_PKG_VERSION"),
        template_version = SCAFFOLD_TEMPLATE_VERSION,
        template = toml_string(&flags.template),
        no_ios = flags.no_ios,
        no_android = flags.no_android,
        package_name = toml_string(&names.package_name),
        title = toml_string(&names.title),
        gpui_version = GPUI_VERSION,
        gpui_package = GPUI_PACKAGE,
        gpui_git = GPUI_GIT,
        gpui_rev = GPUI_REV,
    )
}

fn justfile(names: &AppNames, flags: &ScaffoldFlags) -> String {
    let mut out = String::from(
        r"default:
	just --list

run:
	cargo run

check:
	cargo check

",
    );

    if !flags.no_ios {
        out.push_str(&format!(
            r#"# Build the Rust static library for the iOS simulator and stage it for Xcode.
ios-rust-sim:
	rustup target add aarch64-apple-ios-sim
	cargo build --lib --target aarch64-apple-ios-sim --release
	mkdir -p ios/lib target/mobile/ios-sim
	cp target/aarch64-apple-ios-sim/release/lib{library_name}.a ios/lib/
	cp target/aarch64-apple-ios-sim/release/lib{library_name}.a target/mobile/ios-sim/
	@echo "Built ios/lib/lib{library_name}.a"

# Build the Rust static library for an iOS device and stage it for Xcode.
ios-rust:
	rustup target add aarch64-apple-ios
	cargo build --lib --target aarch64-apple-ios --release
	mkdir -p ios/lib target/mobile/ios
	cp target/aarch64-apple-ios/release/lib{library_name}.a ios/lib/
	cp target/aarch64-apple-ios/release/lib{library_name}.a target/mobile/ios/
	@echo "Built ios/lib/lib{library_name}.a"

alias ios-rust-device := ios-rust

# Generate the Xcode project used by the iOS recipes.
ios-xcodegen:
	cd ios && PATH="/opt/homebrew/bin:/usr/local/bin:$PATH" xcodegen generate

# Build the full iOS simulator app with Xcode.
ios-sim: ios-rust-sim ios-xcodegen
	cd ios && xcodebuild -project {xcode_target_name}.xcodeproj -scheme {xcode_target_name} -configuration Release -sdk iphonesimulator -arch arm64 SYMROOT=build -derivedDataPath build/DerivedData CODE_SIGNING_ALLOWED=NO build

# Build the full iOS device app with Xcode. Set IOS_DEVELOPMENT_TEAM and
# IOS_SIGN_IDENTITY when building for a physical device.
ios: ios-rust ios-xcodegen
	cd ios && xcodebuild -project {xcode_target_name}.xcodeproj -scheme {xcode_target_name} -configuration Release -sdk iphoneos -arch arm64 SYMROOT=build -derivedDataPath build/DerivedData CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="${{IOS_DEVELOPMENT_TEAM:-}}" CODE_SIGN_IDENTITY="${{IOS_SIGN_IDENTITY:-Apple Development}}" build

# Sign a generated device app explicitly with the scaffolded entitlements.
ios-sign app_path="ios/build/Release-iphoneos/{xcode_target_name}.app":
	codesign --force --deep --sign "${{IOS_SIGN_IDENTITY:-Apple Development}}" --entitlements "ios/{ios_source_dir}/Entitlements.plist" "{{{{app_path}}}}"

alias ios-device := ios

# Build the Rust static library for the tvOS simulator.
# tvOS is a Tier 3 Rust target and requires nightly with rust-src:
#   rustup toolchain install nightly
#   rustup component add rust-src --toolchain nightly
tvos-sim:
	cargo +nightly build --lib --target aarch64-apple-tvos-sim --release -Zbuild-std
	mkdir -p target/mobile/tvos-sim
	cp target/aarch64-apple-tvos-sim/release/lib{library_name}.a target/mobile/tvos-sim/
	@echo "Built target/mobile/tvos-sim/lib{library_name}.a"

# Build the Rust static library for a tvOS device.
tvos:
	cargo +nightly build --lib --target aarch64-apple-tvos --release -Zbuild-std
	mkdir -p target/mobile/tvos
	cp target/aarch64-apple-tvos/release/lib{library_name}.a target/mobile/tvos/
	@echo "Built target/mobile/tvos/lib{library_name}.a"

alias tvos-device := tvos

"#,
            library_name = names.library_name,
            xcode_target_name = names.xcode_target_name,
            ios_source_dir = names.ios_source_dir,
        ));
    }

    if !flags.no_android {
        out.push_str(&format!(
            r#"# Build the Rust dynamic library for Android ARM64 and stage it for Gradle.
android-rust:
	rustup target add aarch64-linux-android
	cargo build --lib --target aarch64-linux-android --release
	mkdir -p android/gradle/app/src/main/jniLibs/arm64-v8a target/mobile/android-arm64
	cp target/aarch64-linux-android/release/lib{library_name}.so android/gradle/app/src/main/jniLibs/arm64-v8a/
	cp target/aarch64-linux-android/release/lib{library_name}.so target/mobile/android-arm64/
	@echo "Built android/gradle/app/src/main/jniLibs/arm64-v8a/lib{library_name}.so"

# Validate the generated Android Gradle host without requiring a device.
android-gradle-check:
	cd android/gradle && gradle :app:assembleDebug --dry-run

# Build a debug APK. Requires Android SDK/NDK plus Gradle on PATH.
android-apk: android-rust
	cd android/gradle && gradle :app:assembleDebug

alias android := android-apk
"#,
            library_name = names.library_name,
        ));
    }

    out
}

fn readme(names: &AppNames, flags: &ScaffoldFlags) -> String {
    let mut out = format!(
        "# {title}\n\nRun the desktop app with:\n\n```sh\ncargo run\n```\n\nOr, if you use `just`:\n\n```sh\njust run\n```\n",
        title = names.title,
    );

    if !flags.no_ios {
        out.push_str(&format!(
            "\nBuild the generated iOS app with:\n\n```sh\njust ios-sim\njust ios\n```\n\nBuild the generated tvOS Rust library with:\n\n```sh\njust tvos-sim\njust tvos\n```\n\nThe iOS host lives in `ios/`, uses XcodeGen, and includes `ios/{ios_source_dir}/Entitlements.plist`. To sign an already-built device app explicitly:\n\n```sh\nIOS_SIGN_IDENTITY=\"Apple Development: Your Name\" just ios-sign\n```\n",
            ios_source_dir = names.ios_source_dir,
        ));
    }

    if !flags.no_android {
        out.push_str(&format!(
            "\nBuild the generated Android Rust library and debug APK with:\n\n```sh\njust android-rust\njust android-apk\n```\n\nThe Android host lives in `android/gradle/`, uses Android `NativeActivity`, and loads `lib{library_name}.so` from `app/src/main/jniLibs/arm64-v8a/`. Install the Android SDK/NDK before running the Android recipes.\n",
            library_name = names.library_name,
        ));
    }

    out
}

fn app_rs(names: &AppNames) -> String {
    format!(
        r#"use gpui::*;
use gpui_miniapp::{{MiniApp, MiniAppConfig}};
use gpui_ui_kit::{{AccessibilityExt, AccessibilityScope, Button, ButtonVariant, Heading, Text, ThemeExt}};

pub struct {view_name};

impl {view_name} {{
    pub fn new(cx: &mut Context<Self>) -> Self {{
        let entity_id = cx.entity_id();
        cx.on_release(move |_, cx| {{
            cx.clear_accessible_entity(entity_id);
        }})
        .detach();
        Self
    }}
}}

impl Render for {view_name} {{
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {{
        let theme = cx.theme();

        AccessibilityScope::new(
            cx.entity_id(),
            div()
                .id("app-root")
                .size_full()
                .bg(theme.background)
                .text_color(theme.text_primary)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .p_8()
                .child(Heading::new("{title}"))
                .child(Text::new("A small app composed from toolkit crates."))
                .child(Button::new("refresh", "Refresh").variant(ButtonVariant::Primary)),
        )
    }}
}}

pub fn run_desktop() {{
    MiniApp::run(
        MiniAppConfig::new("{title}")
            .size(1200.0, 780.0)
            .with_theme(true)
            .with_i18n(true),
        |cx| cx.new({view_name}::new),
    );
}}

pub fn open_app_window(cx: &mut App) {{
    let open_result = cx.open_window(
        WindowOptions {{
            window_bounds: None,
            ..Default::default()
        }},
        |_, cx| cx.new({view_name}::new),
    );

    if let Err(error) = open_result {{
        eprintln!("failed to open {title} window: {{error}}");
        return;
    }}

    cx.activate(true);
}}
"#,
        title = rust_string(&names.title),
        view_name = names.view_name,
    )
}

fn lib_rs(names: &AppNames, flags: &ScaffoldFlags) -> String {
    let mut out = format!(
        r"mod app;

pub use app::{{open_app_window, run_desktop, {view_name}}};

",
        view_name = names.view_name,
    );

    if !flags.no_ios {
        out.push_str(&format!(
            r#"#[cfg(any(target_os = "ios", target_os = "tvos"))]
mod mobile {{
    use gpui::*;
    use gpui_ui_kit::accessibility::AccessibilityTree;
    use gpui_ui_kit::{{DesignSystemState, I18nState, ThemeState, ThemeVariant}};

    fn ffi_guard<F, R>(f: F) -> R
    where
        F: FnOnce() -> R + std::panic::UnwindSafe,
        R: Default,
    {{
        match std::panic::catch_unwind(f) {{
            Ok(result) => result,
            Err(_) => {{
                eprintln!("gpui scaffold mobile startup panicked");
                R::default()
            }}
        }}
    }}

    #[unsafe(no_mangle)]
    pub extern "C" fn {ffi_start_symbol}() {{
        ffi_guard(|| {{
            gpui_ios::ios::ffi::set_app_callback(Box::new(|cx: &mut App| {{
                cx.set_global(ThemeState::with_variant(ThemeVariant::default()));
                cx.set_global(DesignSystemState::new());
                cx.set_global(AccessibilityTree::new());
                cx.set_global(I18nState::new());
                crate::app::open_app_window(cx);
            }}));

            gpui_ios::ios::ffi::run_app();
        }});
    }}
}}

"#,
            ffi_start_symbol = names.ffi_start_symbol,
        ));
    }

    if !flags.no_android {
        out.push_str(&format!(
            r#"#[cfg(target_os = "android")]
mod android {{
    use gpui::{{App, AppContext}};
    use gpui_ui_kit::accessibility::AccessibilityTree;
    use gpui_ui_kit::{{DesignSystemState, I18nState, ThemeState, ThemeVariant}};

    #[unsafe(no_mangle)]
    pub fn android_main(app: android_activity::AndroidApp) {{
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("{library_name}"),
        );
        gpui_android::android::jni::install_panic_hook();

        // GPUI runs on the first android_main call only; recreated
        // activities hand their surface to it and state is preserved.
        gpui_android::run_android_app(app, |cx: &mut App| {{
            cx.set_global(ThemeState::with_variant(ThemeVariant::default()));
            cx.set_global(DesignSystemState::new());
            cx.set_global(AccessibilityTree::new());
            cx.set_global(I18nState::new());
            crate::app::open_app_window(cx);
        }});
    }}
}}
"#,
            library_name = rust_string(&names.library_name),
        ));
    }

    out
}

fn main_rs(names: &AppNames) -> String {
    format!(
        "fn main() {{\n    {library_name}::run_desktop();\n}}\n",
        library_name = names.library_name,
    )
}

fn xcode_project_yml(names: &AppNames) -> String {
    format!(
        r#"name: {xcode_target_name}
options:
  bundleIdPrefix: com.example
  deploymentTarget:
    iOS: "15.0"

settings:
  base:
    SWIFT_OBJC_BRIDGING_HEADER: {ios_source_dir}/BridgingHeader.h
    EXCLUDED_ARCHS[sdk=iphonesimulator*]: x86_64

targets:
  {xcode_target_name}:
    type: application
    platform: iOS
    deploymentTarget: "15.0"
    sources:
      - path: {ios_source_dir}
        excludes:
          - Entitlements.plist
    settings:
      base:
        PRODUCT_BUNDLE_IDENTIFIER: {bundle_identifier}
        INFOPLIST_FILE: {ios_source_dir}/Info.plist
        CODE_SIGN_ENTITLEMENTS: {ios_source_dir}/Entitlements.plist
        MARKETING_VERSION: "0.1.0"
        CURRENT_PROJECT_VERSION: "1"
        SWIFT_VERSION: "5.10"
        LIBRARY_SEARCH_PATHS: "$(PROJECT_DIR)/lib"
        ENABLE_USER_SCRIPT_SANDBOXING: false
        DEAD_CODE_STRIPPING: false
        OTHER_LDFLAGS:
          - "-L$(PROJECT_DIR)/lib"
          - "-force_load"
          - "$(PROJECT_DIR)/lib/lib{library_name}.a"
          - "-framework"
          - "Metal"
          - "-framework"
          - "MetalKit"
          - "-framework"
          - "QuartzCore"
          - "-framework"
          - "CoreText"
          - "-framework"
          - "CoreGraphics"
          - "-framework"
          - "CoreFoundation"
          - "-framework"
          - "UIKit"
          - "-framework"
          - "Foundation"
          - "-lc++"
"#,
        xcode_target_name = names.xcode_target_name,
        ios_source_dir = names.ios_source_dir,
        bundle_identifier = names.bundle_identifier,
        library_name = names.library_name,
    )
}

fn swift_app_delegate(names: &AppNames) -> String {
    format!(
        r"import UIKit
import QuartzCore

@main
class AppDelegate: UIResponder, UIApplicationDelegate {{
    var window: UIWindow?
    private var displayLink: CADisplayLink?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {{
        {ffi_start_symbol}()

        displayLink = CADisplayLink(target: self, selector: #selector(renderFrame))
        displayLink?.add(to: .main, forMode: .common)

        return true
    }}

    @objc private func renderFrame() {{
        gpui_ios_request_current_frame()
    }}

    func applicationWillEnterForeground(_ application: UIApplication) {{
        gpui_ios_will_enter_foreground(nil)
    }}

    func applicationDidBecomeActive(_ application: UIApplication) {{
        gpui_ios_did_become_active(nil)
    }}

    func applicationWillResignActive(_ application: UIApplication) {{
        gpui_ios_will_resign_active(nil)
    }}

    func applicationDidEnterBackground(_ application: UIApplication) {{
        gpui_ios_did_enter_background(nil)
    }}

    func applicationWillTerminate(_ application: UIApplication) {{
        displayLink?.invalidate()
    }}
}}
",
        ffi_start_symbol = names.ffi_start_symbol,
    )
}

fn bridging_header(names: &AppNames) -> String {
    format!(
        r"#ifndef {header_guard}
#define {header_guard}

#include <stdint.h>

void {ffi_start_symbol}(void);

void gpui_ios_request_current_frame(void);

// Active GPUI window pointer
void *gpui_ios_get_window(void);

// Scene life cycle (UISceneDelegate)
void gpui_ios_scene_will_connect(void *scene_ptr);
void gpui_ios_scene_did_disconnect(void *scene_ptr);
void gpui_ios_lifecycle_forwarding_will_enter_foreground(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_become_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_will_resign_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_enter_background(void *window_ptr);

void gpui_ios_will_enter_foreground(void *app);
void gpui_ios_did_become_active(void *app);
void gpui_ios_will_resign_active(void *app);
void gpui_ios_did_enter_background(void *app);

#endif
",
        ffi_start_symbol = names.ffi_start_symbol,
        header_guard = format!(
            "{}_BRIDGING_HEADER_H",
            names.library_name.to_ascii_uppercase()
        ),
    )
}

fn info_plist(names: &AppNames) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>$(DEVELOPMENT_LANGUAGE)</string>
	<key>CFBundleDisplayName</key>
	<string>{title}</string>
	<key>CFBundleExecutable</key>
	<string>$(EXECUTABLE_NAME)</string>
	<key>CFBundleIdentifier</key>
	<string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>$(PRODUCT_NAME)</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$(MARKETING_VERSION)</string>
	<key>CFBundleVersion</key>
	<string>$(CURRENT_PROJECT_VERSION)</string>
	<key>LSRequiresIPhoneOS</key>
	<true/>
	<key>UILaunchScreen</key>
	<dict/>
	<key>UIRequiredDeviceCapabilities</key>
	<array>
		<string>metal</string>
	</array>
	<key>UISupportedInterfaceOrientations</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
	<key>UISupportedInterfaceOrientations~ipad</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationPortraitUpsideDown</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
	<key>UIApplicationSceneManifest</key>
	<dict>
		<key>UIApplicationSupportsMultipleScenes</key>
		<false/>
		<key>UISceneConfigurations</key>
		<dict>
			<key>UIWindowSceneSessionRoleApplication</key>
			<array>
				<dict>
					<key>UISceneConfigurationName</key>
					<string>Default Configuration</string>
					<key>UISceneDelegateClassName</key>
					<string>$(PRODUCT_MODULE_NAME).SceneDelegate</string>
				</dict>
			</array>
		</dict>
	</dict>
</dict>
</plist>
"#,
        title = xml_string(&names.title),
    )
}

/// Starting-point privacy manifest. The accessed-API declarations cover
/// what the host shell touches (app-container file metadata, monotonic
/// clocks); submissions must re-audit against the app's own behavior.
fn privacy_info() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>NSPrivacyTracking</key>
	<false/>
	<key>NSPrivacyTrackingDomains</key>
	<array/>
	<key>NSPrivacyCollectedDataTypes</key>
	<array/>
	<key>NSPrivacyAccessedAPITypes</key>
	<array>
		<dict>
			<key>NSPrivacyAccessedAPIType</key>
			<string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
			<key>NSPrivacyAccessedAPITypeReasons</key>
			<array>
				<string>C617.1</string>
			</array>
		</dict>
		<dict>
			<key>NSPrivacyAccessedAPIType</key>
			<string>NSPrivacyAccessedAPICategorySystemBootTime</string>
			<key>NSPrivacyAccessedAPITypeReasons</key>
			<array>
				<string>35F9.1</string>
			</array>
		</dict>
	</array>
</dict>
</plist>
"#
    .to_owned()
}

fn app_icon_contents_json() -> String {
    r#"{
  "images" : [
    {
      "filename" : "icon-1024.png",
      "idiom" : "universal",
      "platform" : "ios",
      "size" : "1024x1024"
    }
  ],
  "info" : {
    "author" : "xcode",
    "version" : 1
  }
}
"#
    .to_owned()
}

fn entitlements_plist() -> String {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
</dict>
</plist>
"#
    .to_owned()
}

fn android_settings_gradle(names: &AppNames) -> String {
    format!(
        r#"pluginManagement {{
    repositories {{
        google()
        mavenCentral()
        gradlePluginPortal()
    }}
}}

dependencyResolutionManagement {{
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {{
        google()
        mavenCentral()
    }}
}}

rootProject.name = "{project_name}Android"
include(":app")
"#,
        project_name = toml_string(&names.xcode_target_name),
    )
}

fn android_root_build_gradle() -> String {
    r#"plugins {
    id("com.android.application") version "8.7.3" apply false
}
"#
    .to_owned()
}

fn android_gradle_properties() -> String {
    r"android.useAndroidX=true
android.nonTransitiveRClass=true
org.gradle.jvmargs=-Xmx2048m -Dfile.encoding=UTF-8
"
    .to_owned()
}

fn android_app_build_gradle(names: &AppNames) -> String {
    format!(
        r#"plugins {{
    id("com.android.application")
}}

android {{
    namespace = "{application_id}"
    compileSdk = 36

    defaultConfig {{
        applicationId = "{application_id}"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"

        ndk {{
            abiFilters += listOf("arm64-v8a")
        }}

        manifestPlaceholders["nativeLibraryName"] = "{library_name}"
    }}

    buildTypes {{
        debug {{
            isDebuggable = true
            isJniDebuggable = true
        }}
        release {{
            isMinifyEnabled = false
        }}
    }}

    sourceSets {{
        getByName("main") {{
            jniLibs.srcDirs("src/main/jniLibs")
        }}
    }}

    packaging {{
        jniLibs {{
            keepDebugSymbols += listOf("*/arm64-v8a/lib{library_name}.so")
        }}
    }}
}}
"#,
        application_id = toml_string(&names.bundle_identifier),
        library_name = toml_string(&names.library_name),
    )
}

/// Python-template manifest: the shared manifest plus the launcher icon
/// staged by the toolkit's build scripts.
fn python_android_manifest() -> String {
    android_manifest().replacen(
        "        android:label=\"@string/app_name\"",
        "        android:icon=\"@mipmap/ic_launcher\"\n        android:label=\"@string/app_name\"",
        1,
    )
}

fn android_manifest() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-feature
        android:name="android.hardware.vulkan.level"
        android:required="false"
        android:version="0" />
    <uses-feature
        android:name="android.hardware.vulkan.version"
        android:required="false"
        android:version="0x00401000" />
    <uses-feature android:glEsVersion="0x00030000" android:required="true" />
    <uses-feature android:name="android.hardware.touchscreen" android:required="false" />

    <application
        android:allowBackup="false"
        android:hardwareAccelerated="true"
        android:label="@string/app_name"
        android:supportsRtl="true"
        android:theme="@style/GpuiTheme">
        <activity
            android:name="dev.gpui.mobile.GpuiActivity"
            android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|keyboard|navigation|uiMode|density"
            android:exported="true"
            android:launchMode="singleTask"
            android:screenOrientation="unspecified">
            <meta-data
                android:name="android.app.lib_name"
                android:value="${nativeLibraryName}" />

            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
        <provider
            android:name="dev.gpui.mobile.GpuiFileProvider"
            android:authorities="${applicationId}.gpui.fileprovider"
            android:exported="false"
            android:grantUriPermissions="true" />
    </application>
</manifest>
"#
    .to_owned()
}

fn android_strings(names: &AppNames) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="app_name">{title}</string>
</resources>
"#,
        title = xml_string(&names.title),
    )
}

fn android_styles() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<resources>
    <style name="GpuiTheme" parent="@android:style/Theme.Material.NoActionBar">
        <item name="android:windowNoTitle">true</item>
        <item name="android:windowActionBar">false</item>
        <item name="android:windowFullscreen">true</item>
        <item name="android:windowDrawsSystemBarBackgrounds">true</item>
        <item name="android:navigationBarColor">#202020</item>
        <item name="android:statusBarColor">#202020</item>
    </style>
</resources>
"#
    .to_owned()
}

fn xml_string(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::tempdir;

    #[test]
    fn normalizes_names_for_cargo_and_rust() -> Result<()> {
        let names = AppNames::new("My Little App")?;

        assert_eq!(names.directory_name, "My Little App");
        assert_eq!(names.package_name, "my-little-app");
        assert_eq!(names.library_name, "my_little_app");
        assert_eq!(names.ffi_start_symbol, "my_little_app_ios_start");
        assert_eq!(names.xcode_target_name, "MyLittleApp");
        assert_eq!(names.ios_source_dir, "MyLittleAppApp");
        assert_eq!(names.bundle_identifier, "com.example.my.little.app");
        assert_eq!(names.title, "My Little App");
        assert_eq!(names.view_name, "MyLittleAppView");

        Ok(())
    }

    #[test]
    fn title_cases_names() {
        assert_eq!(title_case("my-little-app"), "My Little App");
        assert_eq!(title_case("my_little_app"), "My Little App");
        assert_eq!(title_case("my little app"), "My Little App");
        assert_eq!(title_case("My-Little-App"), "My Little App");
        assert_eq!(title_case("single"), "Single");
        assert_eq!(title_case(""), "");
        assert_eq!(title_case("--__  "), "--__  ");
    }

    #[test]
    fn rejects_paths_as_names() {
        AppNames::new("../outside").unwrap_err();
        AppNames::new("nested/app").unwrap_err();
        AppNames::new("").unwrap_err();
    }

    #[test]
    fn creates_a_standalone_app_directory() -> Result<()> {
        let dir = tempdir()?;
        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "demo-app".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;

        assert_eq!(scaffolded.package_name, "demo-app");
        assert!(scaffolded.app_dir.join("Cargo.toml").is_file());
        assert!(scaffolded.app_dir.join("gpui-scaffold.toml").is_file());
        assert!(scaffolded.app_dir.join("Justfile").is_file());
        assert!(scaffolded.app_dir.join("README.md").is_file());
        assert!(scaffolded.app_dir.join("src/app.rs").is_file());
        assert!(scaffolded.app_dir.join("src/lib.rs").is_file());
        assert!(scaffolded.app_dir.join("src/main.rs").is_file());
        assert!(scaffolded.app_dir.join("ios/project.yml").is_file());
        assert!(
            scaffolded
                .app_dir
                .join("ios/DemoAppApp/AppDelegate.swift")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("ios/DemoAppApp/BridgingHeader.h")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("ios/DemoAppApp/Info.plist")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("ios/DemoAppApp/Entitlements.plist")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/settings.gradle.kts")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/app/build.gradle.kts")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/AndroidManifest.xml")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/res/values/strings.xml")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/java/dev/gpui/mobile/GpuiActivity.java")
                .is_file()
        );
        assert!(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/java/dev/gpui/mobile/GpuiFileProvider.java")
                .is_file()
        );

        let android_manifest = fs::read_to_string(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/AndroidManifest.xml"),
        )?;
        assert!(android_manifest.contains("dev.gpui.mobile.GpuiActivity"));
        assert!(android_manifest.contains("dev.gpui.mobile.GpuiFileProvider"));

        let manifest = fs::read_to_string(scaffolded.app_dir.join("Cargo.toml"))?;
        let _: toml::Value = toml::from_str(&manifest)?;
        assert!(manifest.contains("[workspace]"));
        assert!(manifest.contains("crate-type = [\"rlib\", \"staticlib\", \"cdylib\"]"));
        assert!(manifest.contains(&format!(
            r#"gpui = {{ package = "{GPUI_PACKAGE}", git = "{GPUI_GIT}", version = "{GPUI_VERSION}", rev = "{GPUI_REV}", default-features = false }}"#
        )));
        assert!(manifest.contains("gpui-miniapp"));
        assert!(manifest.contains("gpui-ui-kit"));
        assert!(manifest.contains("gpui-ios"));
        assert!(manifest.contains("gpui-android"));
        assert!(manifest.contains("android-activity"));
        assert!(manifest.contains("android_logger"));
        assert!(manifest.contains(&format!("rust-version = \"{RUST_VERSION}\"")));
        assert!(manifest.contains("libc = \"0.2.191\""));
        // Toolkit crates are patched to this checkout so a scaffolded app
        // never mixes crates.io and path copies; renamed sotf-* crates still
        // cannot patch upstream names and stay unpatched.
        let parsed_manifest: toml::Value = toml::from_str(&manifest)?;
        let patches = parsed_manifest["patch"]["crates-io"]
            .as_table()
            .context("generated Cargo.toml must patch toolkit crates")?;
        for package in [
            "block",
            "gpui-design",
            "gpui-ui-kit-macros",
            "gpui-foreign-parent",
        ] {
            assert!(
                patches.contains_key(package),
                "missing [patch.crates-io] entry for {package}"
            );
        }
        assert_eq!(
            patches["block"].get("rev").and_then(toml::Value::as_str),
            Some(BLOCK_PATCH_REV)
        );
        assert!(!manifest.contains("zed-font-kit"));
        assert!(!manifest.contains("sotf-3rdparties/block"));

        let metadata: toml::Value = toml::from_str(&fs::read_to_string(
            scaffolded.app_dir.join("gpui-scaffold.toml"),
        )?)?;
        let metadata = metadata
            .get("scaffold")
            .context("gpui-scaffold.toml must contain [scaffold]")?;
        assert_eq!(
            metadata.get("generator").and_then(toml::Value::as_str),
            Some("gpui-scaffolder")
        );
        assert_eq!(
            metadata
                .get("generator_version")
                .and_then(toml::Value::as_str),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            metadata
                .get("template_version")
                .and_then(toml::Value::as_str),
            Some(SCAFFOLD_TEMPLATE_VERSION)
        );
        assert_eq!(
            metadata.get("package_name").and_then(toml::Value::as_str),
            Some("demo-app")
        );
        assert_eq!(
            metadata.get("gpui_package").and_then(toml::Value::as_str),
            Some(GPUI_PACKAGE)
        );
        assert_eq!(
            metadata.get("gpui_git").and_then(toml::Value::as_str),
            Some(GPUI_GIT)
        );
        assert_eq!(
            metadata.get("gpui_rev").and_then(toml::Value::as_str),
            Some(GPUI_REV)
        );

        let justfile = fs::read_to_string(scaffolded.app_dir.join("Justfile"))?;
        assert!(justfile.contains("ios-sim:"));
        assert!(justfile.contains("ios:"));
        assert!(justfile.contains("ios-rust-sim:"));
        assert!(justfile.contains("ios-xcodegen:"));
        assert!(justfile.contains("xcodebuild"));
        assert!(justfile.contains("ios-sign"));
        assert!(justfile.contains("tvos-sim:"));
        assert!(justfile.contains("tvos:"));
        assert!(justfile.contains("android-rust:"));
        assert!(justfile.contains("android-gradle-check:"));
        assert!(justfile.contains("android-apk:"));

        let project = fs::read_to_string(scaffolded.app_dir.join("ios/project.yml"))?;
        assert!(project.contains("name: DemoApp"));
        assert!(project.contains("CODE_SIGN_ENTITLEMENTS: DemoAppApp/Entitlements.plist"));
        assert!(project.contains("$(PROJECT_DIR)/lib/libdemo_app.a"));

        let app_delegate =
            fs::read_to_string(scaffolded.app_dir.join("ios/DemoAppApp/AppDelegate.swift"))?;
        assert!(app_delegate.contains("demo_app_ios_start()"));
        assert!(app_delegate.contains("gpui_ios_request_current_frame()"));

        let scene_delegate = fs::read_to_string(
            scaffolded
                .app_dir
                .join("ios/DemoAppApp/SceneDelegate.swift"),
        )?;
        assert!(scene_delegate.contains("gpui_ios_scene_will_connect"));
        assert!(scene_delegate.contains("gpui_ios_scene_did_disconnect"));

        let info_plist = fs::read_to_string(scaffolded.app_dir.join("ios/DemoAppApp/Info.plist"))?;
        assert!(info_plist.contains("UIApplicationSceneManifest"));
        assert!(info_plist.contains("$(PRODUCT_MODULE_NAME).SceneDelegate"));

        let app = fs::read_to_string(scaffolded.app_dir.join("src/app.rs"))?;
        assert!(app.contains("MiniApp::run"));
        assert!(app.contains("Demo App"));
        assert!(app.contains("gpui_ui_kit"));
        assert!(app.contains("AccessibilityScope"));
        assert!(app.contains("clear_accessible_entity"));

        let lib = fs::read_to_string(scaffolded.app_dir.join("src/lib.rs"))?;
        assert!(lib.contains("demo_app_ios_start"));
        assert!(lib.contains("gpui_ios::ios::ffi::run_app"));
        assert!(lib.contains("pub fn android_main(app: android_activity::AndroidApp)"));
        assert!(lib.contains("gpui_android::run_android_app(app"));

        let app = fs::read_to_string(scaffolded.app_dir.join("src/main.rs"))?;
        assert!(app.contains("demo_app::run_desktop"));

        let readme = fs::read_to_string(scaffolded.app_dir.join("README.md"))?;
        assert!(readme.contains("just tvos-sim"));
        assert!(readme.contains("just tvos"));
        assert!(readme.contains("just android-rust"));
        assert!(readme.contains("android/gradle"));

        let android_settings = fs::read_to_string(
            scaffolded
                .app_dir
                .join("android/gradle/settings.gradle.kts"),
        )?;
        assert!(android_settings.contains("rootProject.name = \"DemoAppAndroid\""));

        let android_build = fs::read_to_string(
            scaffolded
                .app_dir
                .join("android/gradle/app/build.gradle.kts"),
        )?;
        assert!(android_build.contains("namespace = \"com.example.demo.app\""));
        assert!(android_build.contains("applicationId = \"com.example.demo.app\""));
        assert!(
            android_build.contains("manifestPlaceholders[\"nativeLibraryName\"] = \"demo_app\"")
        );
        assert!(android_build.contains("arm64-v8a"));

        let android_manifest = fs::read_to_string(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/AndroidManifest.xml"),
        )?;
        assert!(android_manifest.contains("dev.gpui.mobile.GpuiActivity"));
        assert!(android_manifest.contains("dev.gpui.mobile.GpuiFileProvider"));
        assert!(android_manifest.contains("android.app.lib_name"));
        assert!(android_manifest.contains("${nativeLibraryName}"));

        let android_strings = fs::read_to_string(
            scaffolded
                .app_dir
                .join("android/gradle/app/src/main/res/values/strings.xml"),
        )?;
        assert!(android_strings.contains("<string name=\"app_name\">Demo App</string>"));

        Ok(())
    }

    #[test]
    fn scaffolded_project_passes_cargo_check() -> Result<()> {
        let dir = tempdir()?;
        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "compile-smoke".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;
        patch_scaffold_for_local_workspace(&scaffolded.app_dir.join("Cargo.toml"))?;

        run_scaffolded_cargo_check(
            &scaffolded.app_dir.join("Cargo.toml"),
            &dir.path().join("target"),
            &["--all-targets"],
            "scaffolded project failed cargo check",
        )?;

        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scaffolded_project_passes_ios_simulator_cargo_check() -> Result<()> {
        let dir = tempdir()?;
        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "ios-smoke".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;
        patch_scaffold_for_local_workspace(&scaffolded.app_dir.join("Cargo.toml"))?;

        run_scaffolded_cargo_check(
            &scaffolded.app_dir.join("Cargo.toml"),
            &dir.path().join("target-ios"),
            &["--lib", "--target", "aarch64-apple-ios-sim"],
            "scaffolded iOS simulator library failed cargo check",
        )?;

        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scaffolded_project_passes_tvos_simulator_cargo_check() -> Result<()> {
        let dir = tempdir()?;
        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "tvos-smoke".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;
        patch_scaffold_for_local_workspace(&scaffolded.app_dir.join("Cargo.toml"))?;

        run_scaffolded_cargo_check_with_toolchain(
            &scaffolded.app_dir.join("Cargo.toml"),
            &dir.path().join("target-tvos"),
            Some("nightly"),
            &["--lib", "--target", "aarch64-apple-tvos-sim", "-Zbuild-std"],
            "scaffolded tvOS simulator library failed cargo check",
        )?;

        Ok(())
    }

    /// Render the scaffold's test-only `gpui` dependency line from the
    /// workspace's own `gpui` spec. A path workspace keeps the canonicalized
    /// snapshot path; a git workspace reuses the exact git remote so Cargo
    /// unifies the renamed package instead of building path and git copies
    /// side by side (duplicate `gpui` crates break every shared trait impl).
    fn local_gpui_dependency(toolkit_root: &Path, workspace_gpui: &toml::Table) -> Result<String> {
        let mut parts = Vec::new();
        if let Some(package) = workspace_gpui.get("package").and_then(toml::Value::as_str) {
            parts.push(format!(r#"package = "{}""#, toml_string(package)));
        }
        if let Some(path) = workspace_gpui.get("path").and_then(toml::Value::as_str) {
            let absolute = toolkit_root.join(path).canonicalize().with_context(|| {
                format!("workspace gpui path dependency does not exist: {path}")
            })?;
            parts.push(format!(r#"path = "{}""#, cargo_path(&absolute)));
            return Ok(format!("gpui = {{ {} }}", parts.join(", ")));
        }
        let git = workspace_gpui
            .get("git")
            .and_then(toml::Value::as_str)
            .context("workspace gpui dependency must declare a path or git source")?;
        parts.push(format!(r#"git = "{}""#, toml_string(git)));
        for key in ["version", "rev", "tag", "branch"] {
            if let Some(value) = workspace_gpui.get(key).and_then(toml::Value::as_str) {
                parts.push(format!(r#"{key} = "{}""#, toml_string(value)));
            }
        }
        if let Some(default_features) = workspace_gpui
            .get("default-features")
            .and_then(toml::Value::as_bool)
        {
            parts.push(format!("default-features = {default_features}"));
        }
        Ok(format!("gpui = {{ {} }}", parts.join(", ")))
    }

    /// Keep compile-smoke tests resolving against the local workspace. The
    /// template already emits the workspace's own `gpui` git spec, so for a
    /// git workspace the replacement below is the identity and the smoke
    /// test checks the shipped line as-is; only a path-based workspace spec
    /// is rewritten, to its canonicalized snapshot path. Any crates.io
    /// patches still declared by the local workspace manifest are inherited;
    /// the git flow additionally relies on Cargo's cached git checkout when
    /// resolving offline.
    fn patch_scaffold_for_local_workspace(manifest_path: &Path) -> Result<()> {
        let toolkit_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        let workspace_manifest: toml::Value = toml::from_str(include_str!("../../../Cargo.toml"))?;
        let crates_io_patches = workspace_manifest
            .get("patch")
            .and_then(|patch| patch.get("crates-io"))
            .and_then(toml::Value::as_table);
        let workspace_gpui = workspace_manifest
            .get("workspace")
            .and_then(|workspace| workspace.get("dependencies"))
            .and_then(|dependencies| dependencies.get("gpui"))
            .and_then(toml::Value::as_table)
            .context("workspace manifest must declare a gpui dependency")?;

        let mut manifest = fs::read_to_string(manifest_path)?;
        let generated_gpui = format!(
            r#"gpui = {{ package = "{GPUI_PACKAGE}", git = "{GPUI_GIT}", version = "{GPUI_VERSION}", rev = "{GPUI_REV}", default-features = false }}"#
        );
        let local_gpui = local_gpui_dependency(&toolkit_root, workspace_gpui)?;
        if !manifest.contains(&generated_gpui) {
            bail!("generated scaffold must contain the expected GPUI Git dependency");
        }
        manifest = manifest.replace(&generated_gpui, &local_gpui);

        #[cfg(target_os = "macos")]
        {
            let has_metal_compiler = Command::new("xcrun")
                .args(["metal", "--version"])
                .output()
                .is_ok_and(|out| out.status.success());
            if !has_metal_compiler
                && let Some(workspace_gpui_apple) = workspace_manifest
                    .get("workspace")
                    .and_then(|workspace| workspace.get("dependencies"))
                    .and_then(|dependencies| dependencies.get("gpui_apple"))
                    .and_then(toml::Value::as_table)
            {
                let mut apple_dep = local_gpui_dependency(&toolkit_root, workspace_gpui_apple)?;
                apple_dep = apple_dep.replacen("gpui = {", "gpui_apple = {", 1);
                let apple_dep = apple_dep
                    .strip_suffix(" }")
                    .map_or(apple_dep.clone(), |prefix| {
                        format!(r#"{prefix}, features = ["runtime_shaders"] }}"#)
                    });
                manifest = manifest.replacen(
                    "[dependencies]\n",
                    &format!("[dependencies]\n{apple_dep}\n"),
                    1,
                );
            }
        }

        let inherited: Vec<(&String, &toml::Value)> =
            crates_io_patches.map_or_default(|table| table.iter().collect());
        if inherited.is_empty() {
            fs::write(manifest_path, manifest)?;
            return Ok(());
        }
        let generated_manifest: toml::Value = toml::from_str(&manifest)?;
        let existing_patches = generated_manifest
            .get("patch")
            .and_then(|patch| patch.get("crates-io"))
            .and_then(toml::Value::as_table);
        manifest.push_str("\n# Test-only patches inherited from the local workspace.\n");
        if existing_patches.is_none() {
            manifest.push_str("[patch.crates-io]\n");
        }
        for (name, dependency) in inherited {
            if existing_patches.is_some_and(|table| table.contains_key(name)) {
                continue;
            }

            if let Some(relative_path) = dependency.get("path").and_then(toml::Value::as_str) {
                let path = toolkit_root.join(relative_path).canonicalize()?;
                manifest.push_str(&format!(
                    "{name} = {{ path = \"{}\" }}\n",
                    cargo_path(&path),
                ));
                continue;
            }

            let git = dependency
                .get("git")
                .and_then(toml::Value::as_str)
                .with_context(|| {
                    format!("workspace crates.io patch {name} must have a path or git")
                })?;
            let rev = dependency
                .get("rev")
                .and_then(toml::Value::as_str)
                .with_context(|| format!("workspace crates.io Git patch {name} must have a rev"))?;
            // Carry a package rename through: the fork's block crate is
            // published as sotf-block, so an unrenamed patch entry no
            // longer matches any package at the pinned rev.
            let package_part = dependency
                .get("package")
                .and_then(toml::Value::as_str)
                .map_or_else(String::new, |package| {
                    format!("package = \"{}\", ", toml_string(package))
                });
            manifest.push_str(&format!(
                "{name} = {{ {package_part}git = \"{}\", rev = \"{}\" }}\n",
                toml_string(git),
                toml_string(rev),
            ));
        }
        fs::write(manifest_path, manifest)?;
        Ok(())
    }

    fn run_scaffolded_cargo_check(
        manifest_path: &Path,
        target_dir: &Path,
        extra_args: &[&str],
        failure_context: &str,
    ) -> Result<()> {
        run_scaffolded_cargo_check_with_toolchain(
            manifest_path,
            target_dir,
            None,
            extra_args,
            failure_context,
        )
    }

    fn run_scaffolded_cargo_check_with_toolchain(
        manifest_path: &Path,
        target_dir: &Path,
        toolchain: Option<&str>,
        extra_args: &[&str],
        failure_context: &str,
    ) -> Result<()> {
        let mut command = if let Some(toolchain) = toolchain {
            let mut command = Command::new("rustup");
            command.args(["run", toolchain, "cargo"]);
            command
        } else {
            Command::new(env!("CARGO"))
        };
        command
            .arg("check")
            .arg("--manifest-path")
            .arg(manifest_path)
            .env("CARGO_TARGET_DIR", target_dir);
        command.args(extra_args);

        let output = command
            .output()
            .with_context(|| format!("failed to run cargo check: {failure_context}"))?;

        if !output.status.success() {
            bail!(
                "{failure_context}\nstatus: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }

        Ok(())
    }

    #[test]
    fn generated_gpui_spec_matches_workspace() -> Result<()> {
        // The scaffolded app and the path-based toolkit crates must share
        // one `gpui` crate instance: same package, source, version, and
        // feature selection as the workspace dependency. A merely equal
        // version from another source (the old public Zed tag) still
        // builds a second `gpui` crate and splits every shared type, and
        // the smoke tests used to patch the shipped line away so nothing
        // caught the mismatch.
        let workspace_manifest: toml::Value = toml::from_str(include_str!("../../../Cargo.toml"))?;
        let workspace_gpui = workspace_manifest
            .get("workspace")
            .and_then(|workspace| workspace.get("dependencies"))
            .and_then(|dependencies| dependencies.get("gpui"))
            .and_then(toml::Value::as_table)
            .context("workspace manifest must declare a gpui dependency")?;
        assert_eq!(
            workspace_gpui.get("package").and_then(toml::Value::as_str),
            Some(GPUI_PACKAGE)
        );
        assert_eq!(
            workspace_gpui.get("git").and_then(toml::Value::as_str),
            Some(GPUI_GIT)
        );
        assert_eq!(
            workspace_gpui.get("version").and_then(toml::Value::as_str),
            Some(GPUI_VERSION)
        );
        assert_eq!(
            workspace_gpui.get("rev").and_then(toml::Value::as_str),
            Some(GPUI_REV)
        );
        assert_eq!(
            workspace_gpui
                .get("default-features")
                .and_then(toml::Value::as_bool),
            Some(false)
        );
        let workspace_rust_version = workspace_manifest
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
            .and_then(|package| package.get("rust-version"))
            .and_then(toml::Value::as_str)
            .context("workspace manifest must declare a rust-version")?;
        assert_eq!(workspace_rust_version, RUST_VERSION);
        let workspace_block_rev = workspace_manifest
            .get("patch")
            .and_then(|patch| patch.get("crates-io"))
            .and_then(|crates| crates.get("block"))
            .and_then(|block| block.get("rev"))
            .and_then(toml::Value::as_str)
            .context("workspace manifest must declare [patch.crates-io].block.rev")?;
        assert_eq!(workspace_block_rev, BLOCK_PATCH_REV);
        // And the rendered template line is exactly what the local
        // workspace rendering produces, so the smoke-test patch is the
        // identity for a git workspace.
        let toolkit_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        assert_eq!(
            local_gpui_dependency(&toolkit_root, workspace_gpui)?,
            format!(
                r#"gpui = {{ package = "{GPUI_PACKAGE}", git = "{GPUI_GIT}", version = "{GPUI_VERSION}", rev = "{GPUI_REV}", default-features = false }}"#
            )
        );
        Ok(())
    }

    #[test]
    fn package_name_normalizes_edge_cases() {
        assert_eq!(package_name("my app"), "my-app");
        assert_eq!(package_name("123-app"), "app-123-app");
        assert_eq!(package_name(""), "gpui-app");
        assert_eq!(package_name("app"), "app");
    }

    #[test]
    fn pascal_case_normalizes_edge_cases() {
        assert_eq!(pascal_case("my-app"), "MyApp");
        assert_eq!(pascal_case("123"), "App123");
        assert_eq!(pascal_case(""), "App");
    }

    #[test]
    fn title_case_numbers_and_symbols() {
        assert_eq!(title_case("123-app"), "123 App");
        assert_eq!(title_case("under_score"), "Under Score");
    }

    #[test]
    fn separated_identifier_respects_separator() {
        assert_eq!(separated_identifier("my app", '_'), "my_app");
        assert_eq!(separated_identifier("a--b", '-'), "a-b");
    }

    #[test]
    fn relative_path_handles_edge_cases() {
        let base = Path::new("/a/b/c");
        let target = Path::new("/a/b/c");
        assert_eq!(relative_path(base, target), PathBuf::from("."));

        let target = Path::new("/x/y/z");
        assert_eq!(relative_path(base, target), PathBuf::from("../../../x/y/z"));
    }

    #[test]
    fn toolkit_root_discovery_uses_runtime_executable_location() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().join("moved-gpui-toolkit");
        fs::create_dir_all(root.join("crates/gpui-scaffolder"))?;
        fs::create_dir_all(root.join("crates/gpui-miniapp"))?;
        let executable = root.join("target/debug/gpui-scaffolder");
        fs::create_dir_all(executable.parent().context("executable has no parent")?)?;
        fs::write(&executable, "")?;

        assert_eq!(
            toolkit_root_from(None, Some(&executable))?,
            root.canonicalize()?
        );
        Ok(())
    }

    #[test]
    fn toolkit_root_configuration_overrides_executable_location() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path().join("configured-gpui-toolkit");
        fs::create_dir_all(root.join("crates/gpui-scaffolder"))?;
        fs::create_dir_all(root.join("crates/gpui-miniapp"))?;

        assert_eq!(
            toolkit_root_from(Some(&root), Some(Path::new("/not/a/toolkit/binary")))?,
            root.canonicalize()?
        );
        Ok(())
    }

    #[test]
    fn string_escaping_helpers() {
        assert_eq!(toml_string(r#"a\"b"#), r#"a\\\"b"#);
        assert_eq!(rust_string(r#"a\"b"#), r#"a\\\"b"#);
        assert_eq!(cargo_path(Path::new(r"C:\path")), "C:/path");
    }

    #[test]
    fn toml_string_escapes_control_characters() -> Result<()> {
        let value = "line one\nline two\t\u{0008}\u{000C}\r\u{0001}\u{007F}";
        let manifest = format!("value = \"{}\"", toml_string(value));
        let parsed: toml::Value = toml::from_str(&manifest)?;

        assert_eq!(parsed["value"].as_str(), Some(value));
        Ok(())
    }

    #[test]
    fn cargo_toml_escapes_package_name_and_path() {
        let names = AppNames::new("demo-app").unwrap();
        let dependencies = DependencyPaths {
            miniapp: Path::new("/tmp/miniapp").to_path_buf(),
            ui_kit: Path::new("/tmp/ui-kit").to_path_buf(),
            ios: Path::new("/tmp/ios").to_path_buf(),
            android: Path::new("/tmp/android").to_path_buf(),
        };
        let toml = cargo_toml(
            &names,
            &dependencies,
            &ScaffoldFlags::default(),
            Path::new("/tmp/demo-app"),
            Path::new("/tmp"),
        );
        assert!(toml.contains("name = \"demo-app\""));
        assert!(toml.contains("name = \"demo_app\""));
        assert!(toml.contains("/tmp/miniapp"));
        assert!(toml.contains("/tmp/ui-kit"));
        assert!(toml.contains("/tmp/ios"));
        assert!(toml.contains("/tmp/android"));
    }

    #[test]
    fn app_names_reject_non_ascii_input() {
        let error = AppNames::new("café").expect_err("non-ASCII app name must fail");
        assert!(error.to_string().contains("only ASCII"));
    }

    #[test]
    fn generated_mobile_ffi_guard_reports_panics() -> Result<()> {
        let names = AppNames::new("mobile-guard")?;
        let source = lib_rs(&names, &ScaffoldFlags::default());

        assert!(source.contains("gpui scaffold mobile startup panicked"));
        Ok(())
    }

    #[test]
    fn app_names_with_numeric_start_get_prefix() {
        let names = AppNames::new("123-demo").unwrap();
        assert_eq!(names.package_name, "app-123-demo");
        assert_eq!(names.view_name, "App123DemoView");
    }

    #[test]
    fn scaffold_refuses_existing_non_empty_directory() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("existing");
        fs::create_dir(&output)?;
        fs::write(output.join("file.txt"), "x")?;

        scaffold_app(&ScaffoldOptions {
            name: "existing".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })
        .unwrap_err();

        Ok(())
    }

    #[test]
    fn scaffold_force_replaces_empty_directory() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("empty");
        fs::create_dir(&output)?;

        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "empty".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: true,
            dry_run: false,
        })?;

        assert!(scaffolded.app_dir.join("Cargo.toml").is_file());
        Ok(())
    }

    #[test]
    fn scaffold_force_replaces_system_metadata_only_directory() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("finder-touched");
        fs::create_dir(&output)?;
        fs::write(output.join(".DS_Store"), "metadata")?;

        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "finder-touched".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: true,
            dry_run: false,
        })?;

        assert!(scaffolded.app_dir.join("Cargo.toml").is_file());
        assert!(!scaffolded.app_dir.join(".DS_Store").exists());
        Ok(())
    }

    #[test]
    fn replacement_never_removes_files_added_after_validation() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("changed");
        fs::create_dir(&output)?;
        ensure_directory_is_replaceable(&output)?;
        let added_file = output.join("added-after-validation.txt");
        fs::write(&added_file, "keep")?;

        assert!(replace_directory(&output).is_err());
        assert!(added_file.is_file());
        Ok(())
    }

    #[test]
    fn scaffold_force_refuses_file_collision() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("existing");
        fs::write(&output, "x")?;

        scaffold_app(&ScaffoldOptions {
            name: "existing".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: true,
            dry_run: false,
        })
        .unwrap_err();

        Ok(())
    }

    #[test]
    fn scaffold_dry_run_does_not_write_files() -> Result<()> {
        let dir = tempdir()?;
        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "preview".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: true,
        })?;

        assert_eq!(scaffolded.package_name, "preview");
        assert_eq!(
            scaffolded.app_dir,
            dir.path().canonicalize()?.join("preview")
        );
        assert!(!scaffolded.app_dir.exists());
        assert!(!scaffolded.app_dir.join("gpui-scaffold.toml").exists());

        Ok(())
    }

    #[test]
    fn preview_enumerates_exact_generated_files_without_writing() -> Result<()> {
        let dir = tempdir()?;
        let preview = preview_scaffold(&ScaffoldOptions {
            name: "preview-app".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;

        assert_eq!(preview.app.package_name, "preview-app");
        assert!(
            preview
                .files
                .iter()
                .any(|path| path.ends_with("Cargo.toml"))
        );
        assert!(
            preview
                .files
                .iter()
                .any(|path| path.ends_with("ios/PreviewAppApp/AppDelegate.swift"))
        );
        assert!(
            preview
                .files
                .iter()
                .any(|path| path.ends_with("ios/PreviewAppApp/SceneDelegate.swift"))
        );
        assert!(
            preview
                .files
                .iter()
                .any(|path| path.ends_with("android/gradle/app/build.gradle.kts"))
        );
        assert!(preview.files.iter().all(|path| !path.exists()));

        Ok(())
    }

    #[test]
    fn preview_matches_the_complete_generated_file_set() -> Result<()> {
        let dir = tempdir()?;
        let options = ScaffoldOptions {
            name: "preview-complete".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        };
        let preview = preview_scaffold(&options)?;
        let scaffolded = scaffold_app(&options)?;
        let expected = preview
            .files
            .iter()
            .map(|path| {
                path.strip_prefix(&scaffolded.app_dir)
                    .map(Path::to_path_buf)
            })
            .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
        let actual = generated_file_paths(&scaffolded.app_dir, &scaffolded.app_dir)?;

        assert_eq!(actual, expected);
        Ok(())
    }

    fn generated_file_paths(
        root: &Path,
        directory: &Path,
    ) -> Result<std::collections::BTreeSet<PathBuf>> {
        let mut paths = std::collections::BTreeSet::new();
        let mut directories = vec![directory.to_path_buf()];
        while let Some(directory) = directories.pop() {
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                let path = entry.path();
                if entry.file_type()?.is_dir() {
                    directories.push(path);
                } else if entry.file_type()?.is_file() {
                    paths.insert(path.strip_prefix(root)?.to_path_buf());
                }
            }
        }
        Ok(paths)
    }

    #[test]
    fn scaffold_dry_run_force_keeps_empty_directory() -> Result<()> {
        let dir = tempdir()?;
        let output = dir.path().join("empty");
        fs::create_dir(&output)?;

        let scaffolded = scaffold_app(&ScaffoldOptions {
            name: "empty".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: true,
            dry_run: true,
        })?;

        assert_eq!(scaffolded.app_dir, output.canonicalize()?);
        assert!(output.is_dir());
        assert!(fs::read_dir(&output)?.next().is_none());

        Ok(())
    }

    #[test]
    fn scaffold_dry_run_preserves_collision_rules() -> Result<()> {
        let dir = tempdir()?;
        let empty = dir.path().join("empty");
        fs::create_dir(&empty)?;

        scaffold_app(&ScaffoldOptions {
            name: "empty".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: true,
        })
        .unwrap_err();

        let non_empty = dir.path().join("non-empty");
        fs::create_dir(&non_empty)?;
        fs::write(non_empty.join("file.txt"), "x")?;

        scaffold_app(&ScaffoldOptions {
            name: "non-empty".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: true,
            dry_run: true,
        })
        .unwrap_err();
        assert!(non_empty.join("file.txt").is_file());

        Ok(())
    }

    fn options_with_flags(
        dir: &Path,
        name: &str,
        flags: ScaffoldFlags,
    ) -> (ScaffoldOptions, ScaffoldFlags) {
        (
            ScaffoldOptions {
                name: name.to_owned(),
                output_dir: dir.to_path_buf(),
                force: false,
                dry_run: false,
            },
            flags,
        )
    }

    #[test]
    fn unknown_template_is_rejected_without_writing() -> Result<()> {
        let dir = tempdir()?;
        let flags = ScaffoldFlags {
            template: "tabs".to_owned(),
            ..ScaffoldFlags::default()
        };
        let (options, flags) = options_with_flags(dir.path(), "bad-template", flags);

        let scaffold_error =
            scaffold_app_with_flags(&options, &flags).expect_err("unknown template must fail");
        assert!(scaffold_error.to_string().contains("unknown template"));
        assert!(!dir.path().join("bad-template").exists());

        let preview_error = preview_scaffold_with_flags(&options, &flags)
            .expect_err("unknown template must fail preview");
        assert!(preview_error.to_string().contains("unknown template"));

        Ok(())
    }

    #[test]
    fn python_mobile_template_generates_python_project_without_rust_crate() -> Result<()> {
        let dir = tempdir()?;
        let flags = ScaffoldFlags {
            template: PYTHON_MOBILE_TEMPLATE.to_owned(),
            ..ScaffoldFlags::default()
        };
        let (options, flags) = options_with_flags(dir.path(), "python-demo", flags);

        let preview = preview_scaffold_with_flags(&options, &flags)?;
        assert!(
            preview.files.iter().all(|path| !path.exists()),
            "preview must not write files"
        );

        let scaffolded = scaffold_app_with_flags(&options, &flags)?;
        let app_dir = &scaffolded.app_dir;
        // Python sources and identity, but no generated Rust crate.
        assert!(app_dir.join("app/main_app.py").is_file());
        assert!(app_dir.join("gpui-mobile.toml").is_file());
        assert!(!app_dir.join("Cargo.toml").exists());
        assert!(!app_dir.join("src").exists());

        let manifest = fs::read_to_string(app_dir.join("gpui-mobile.toml"))?;
        let _: toml::Value = toml::from_str(&manifest)?;
        assert!(manifest.contains("bundle_identifier = \"com.example.python.demo\""));
        assert!(manifest.contains("entry = \"main_app.py\""));

        let justfile = fs::read_to_string(app_dir.join("Justfile"))?;
        assert!(justfile.contains("preflight:"));
        assert!(justfile.contains("ios-sim:"));
        assert!(justfile.contains("android-apk:"));
        assert!(justfile.contains("android-gradle-check:"));
        assert!(justfile.contains("crates/gpui-python-runtime/mobile"));
        assert!(justfile.contains("env_var_or_default(\"ANDROID_HOME\""));
        assert!(justfile.contains("env_var_or_default(\"JAVA_HOME\""));
        assert!(justfile.contains("command -v xcodegen"));
        assert!(!justfile.contains("/opt/homebrew"));
        assert!(!justfile.contains("/Applications/Android Studio.app"));

        let python_gradle =
            fs::read_to_string(app_dir.join("android/gradle/app/build.gradle.kts"))?;
        assert!(python_gradle.contains("compileSdk = 36"));
        assert!(python_gradle.contains("targetSdk = 36"));

        let native_dir = tempdir()?;
        let native_app = scaffold_app(&ScaffoldOptions {
            name: "sdk-parity".to_owned(),
            output_dir: native_dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        })?;
        let native_gradle =
            fs::read_to_string(native_app.app_dir.join("android/gradle/app/build.gradle.kts"))?;
        assert!(native_gradle.contains("compileSdk = 36"));
        assert!(native_gradle.contains("targetSdk = 36"));

        let metadata = fs::read_to_string(app_dir.join("gpui-scaffold.toml"))?;
        assert!(metadata.contains("template = \"python-mobile\""));

        // Platform flags still select the shells.
        let desktop_only = ScaffoldFlags {
            template: PYTHON_MOBILE_TEMPLATE.to_owned(),
            no_ios: true,
            no_android: true,
        };
        let (options, flags) = options_with_flags(dir.path(), "python-bare", desktop_only);
        let preview = preview_scaffold_with_flags(&options, &flags)?;
        let relative: Vec<String> = preview
            .files
            .iter()
            .map(|path| {
                path.strip_prefix(&preview.app.app_dir)
                    .map_or_default(|relative| relative.to_string_lossy().into_owned())
            })
            .collect();
        assert!(!relative.iter().any(|path| path.starts_with("ios")));
        assert!(!relative.iter().any(|path| path.starts_with("android")));
        assert!(relative.iter().any(|path| path == "app/main_app.py"));

        Ok(())
    }

    #[test]
    fn platform_flags_control_the_generated_project() -> Result<()> {
        for (case, flags, expected_files) in [
            (
                "desktop-only",
                ScaffoldFlags {
                    no_ios: true,
                    no_android: true,
                    ..ScaffoldFlags::default()
                },
                8,
            ),
            (
                "no-ios",
                ScaffoldFlags {
                    no_ios: true,
                    ..ScaffoldFlags::default()
                },
                21,
            ),
            (
                "no-android",
                ScaffoldFlags {
                    no_android: true,
                    ..ScaffoldFlags::default()
                },
                15,
            ),
            ("full", ScaffoldFlags::default(), 28),
        ] {
            let dir = tempdir()?;
            let name = format!("flagged-{case}");
            let (options, flags) = options_with_flags(dir.path(), &name, flags);
            let preview = preview_scaffold_with_flags(&options, &flags)?;
            assert_eq!(preview.files.len(), expected_files, "case {case}");
            assert!(
                preview.files.iter().all(|path| !path.exists()),
                "case {case}: preview must not write files"
            );

            let scaffolded = scaffold_app_with_flags(&options, &flags)?;
            let actual = generated_file_paths(&scaffolded.app_dir, &scaffolded.app_dir)?;
            let expected = preview
                .files
                .iter()
                .map(|path| {
                    path.strip_prefix(&scaffolded.app_dir)
                        .map(Path::to_path_buf)
                })
                .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
            assert_eq!(actual, expected, "case {case}: preview must equal apply");

            // Match on app-relative paths: the app name itself may contain
            // substrings like "ios" (e.g. "flagged-no-ios").
            let relative: Vec<String> = preview
                .files
                .iter()
                .map(|path| {
                    path.strip_prefix(&scaffolded.app_dir)
                        .map_or_default(|relative| relative.to_string_lossy().into_owned())
                })
                .collect();
            let has_ios = relative.iter().any(|path| path.contains("ios"));
            let has_android = relative.iter().any(|path| path.contains("android"));
            assert_eq!(has_ios, !flags.no_ios, "case {case}");
            assert_eq!(has_android, !flags.no_android, "case {case}");

            let manifest = fs::read_to_string(scaffolded.app_dir.join("Cargo.toml"))?;
            let _: toml::Value = toml::from_str(&manifest)?;
            assert_eq!(manifest.contains("gpui-ios"), !flags.no_ios, "case {case}");
            assert_eq!(
                manifest.contains("gpui-android"),
                !flags.no_android,
                "case {case}"
            );
            // Desktop core is unconditional.
            assert!(manifest.contains("gpui-miniapp"), "case {case}");
            assert!(manifest.contains("gpui-ui-kit"), "case {case}");

            let lib = fs::read_to_string(scaffolded.app_dir.join("src/lib.rs"))?;
            assert_eq!(
                lib.contains("gpui_ios::ios::ffi::run_app"),
                !flags.no_ios,
                "case {case}"
            );
            assert_eq!(
                lib.contains("android_main"),
                !flags.no_android,
                "case {case}"
            );

            let justfile = fs::read_to_string(scaffolded.app_dir.join("Justfile"))?;
            assert!(justfile.contains("cargo run"), "case {case}");
            assert_eq!(justfile.contains("ios-sim:"), !flags.no_ios, "case {case}");
            assert_eq!(
                justfile.contains("android-apk:"),
                !flags.no_android,
                "case {case}"
            );

            let readme = fs::read_to_string(scaffolded.app_dir.join("README.md"))?;
            assert_eq!(
                readme.contains("just ios-sim"),
                !flags.no_ios,
                "case {case}"
            );
            assert_eq!(
                readme.contains("just android-apk"),
                !flags.no_android,
                "case {case}"
            );
        }
        Ok(())
    }

    #[test]
    fn scaffold_metadata_records_template_and_platform_flags() -> Result<()> {
        let dir = tempdir()?;
        let flags = ScaffoldFlags {
            no_android: true,
            ..ScaffoldFlags::default()
        };
        let (options, flags) = options_with_flags(dir.path(), "meta-app", flags);
        let scaffolded = scaffold_app_with_flags(&options, &flags)?;
        let metadata: toml::Value = toml::from_str(&fs::read_to_string(
            scaffolded.app_dir.join("gpui-scaffold.toml"),
        )?)?;
        let metadata = metadata
            .get("scaffold")
            .context("gpui-scaffold.toml must contain [scaffold]")?;
        assert_eq!(
            metadata.get("template").and_then(toml::Value::as_str),
            Some("default")
        );
        assert_eq!(
            metadata.get("no_ios").and_then(toml::Value::as_bool),
            Some(false)
        );
        assert_eq!(
            metadata.get("no_android").and_then(toml::Value::as_bool),
            Some(true)
        );
        Ok(())
    }

    #[test]
    fn default_flag_output_matches_unflagged_api() -> Result<()> {
        let dir = tempdir()?;
        let options = ScaffoldOptions {
            name: "parity-app".to_owned(),
            output_dir: dir.path().to_path_buf(),
            force: false,
            dry_run: false,
        };
        let preview = preview_scaffold(&options)?;
        let (flagged_options, flags) =
            options_with_flags(dir.path(), "parity-app", ScaffoldFlags::default());
        let flagged_preview = preview_scaffold_with_flags(&flagged_options, &flags)?;
        assert_eq!(preview, flagged_preview);
        Ok(())
    }

    #[test]
    fn write_file_creates_parents_and_replaces_atomically() -> Result<()> {
        let dir = tempdir()?;
        let target = dir.path().join("nested").join("deep").join("file.txt");

        write_file(&target, "first")?;
        assert_eq!(fs::read_to_string(&target)?, "first");

        write_file(&target, "second")?;
        assert_eq!(fs::read_to_string(&target)?, "second");

        // No same-directory temporary files may survive the rename.
        let leftovers = fs::read_dir(target.parent().context("target has no parent")?)?
            .collect::<std::io::Result<Vec<_>>>()?;
        assert_eq!(leftovers.len(), 1);
        Ok(())
    }

    #[test]
    fn toolkit_dependency_paths_match_direct_relative_paths() {
        for (from, root) in [
            ("/toolkit/out/my-app", "/toolkit"),
            ("/other/out/my-app", "/toolkit"),
            ("/toolkit", "/toolkit"),
        ] {
            let from = Path::new(from);
            let root = Path::new(root);
            let dependencies = toolkit_dependency_paths(from, root);
            assert_eq!(
                dependencies.miniapp,
                relative_path(from, &root.join("crates/gpui-miniapp"))
            );
            assert_eq!(
                dependencies.ui_kit,
                relative_path(from, &root.join("crates/gpui-ui-kit"))
            );
            assert_eq!(
                dependencies.ios,
                relative_path(from, &root.join("crates/gpui-ios"))
            );
            assert_eq!(
                dependencies.android,
                relative_path(from, &root.join("crates/gpui-android"))
            );
        }
    }

    #[test]
    fn android_java_sources_match_toolkit_checkout() -> Result<()> {
        let root = toolkit_root()?;
        let sources = android_java_sources(&root)?;
        assert_eq!(sources.len(), GPUI_ANDROID_JAVA_FILES.len());

        // The embedded list must cover every Java source in the checkout,
        // or generated projects stop compiling when the host gains a file.
        let mut checkout_files: Vec<String> = fs::read_dir(root.join(GPUI_ANDROID_JAVA_DIR))?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<_>>()?;
        checkout_files.sort();
        assert_eq!(checkout_files, GPUI_ANDROID_JAVA_FILES);

        // Whatever the `mobile` feature selects, the content must equal the
        // checkout files so embedded and runtime payloads cannot diverge.
        for (file_name, contents) in sources {
            assert_eq!(
                contents,
                fs::read_to_string(root.join(GPUI_ANDROID_JAVA_DIR).join(file_name))?
            );
        }
        Ok(())
    }

    #[test]
    fn cargo_toml_patch_paths_match_direct_relative_paths() -> Result<()> {
        let names = AppNames::new("patch-check")?;
        let flags = ScaffoldFlags::default();
        for (from, root) in [
            ("/toolkit/out/patch-check", "/toolkit"),
            ("/other/out/patch-check", "/toolkit"),
            ("/toolkit", "/toolkit"),
        ] {
            let from = Path::new(from);
            let root = Path::new(root);
            let deps = toolkit_dependency_paths(from, root);
            let rendered = cargo_toml(&names, &deps, &flags, from, root);
            let parsed: toml::Value = toml::from_str(&rendered)?;
            let patches = parsed["patch"]["crates-io"]
                .as_table()
                .context("generated Cargo.toml must have [patch.crates-io]")?;
            for (package, crate_dir) in TOOLKIT_PATCH_CRATES {
                let expected = cargo_path(&relative_path(from, &root.join(crate_dir)));
                let actual = patches
                    .get(*package)
                    .and_then(|entry| entry.get("path"))
                    .and_then(toml::Value::as_str);
                assert_eq!(actual, Some(expected.as_str()), "package {package}");
            }
        }
        Ok(())
    }

    #[test]
    fn create_scaffold_directories_tracks_ancestors_for_deduplication() -> Result<()> {
        let dir = tempdir()?;
        let app_dir = dir.path().join("dedup-app");
        let names = AppNames::new("dedup-app")?;
        let flags = ScaffoldFlags::default();
        let created = create_scaffold_directories(&app_dir, &names, &flags)?;

        assert!(created.contains(&app_dir));
        assert!(created.contains(&app_dir.join("src")));
        assert!(created.contains(&app_dir.join("ios")));
        assert!(created.contains(&app_dir.join("ios").join(&names.ios_source_dir)));
        assert!(created.contains(&app_dir.join("android/gradle")));
        assert!(
            created.contains(&app_dir.join("android/gradle/app/src/main/java/dev/gpui/mobile"))
        );
        Ok(())
    }
}
