//! Android host for Python-authored GPUI apps.
//!
//! `NativeActivity` loads this `.so` and calls `android_main`, which
//! extracts the bundled `CPython` home + app assets into internal storage
//! (mirroring the `CPython` Android testbed), points the interpreter at
//! them, and launches the shared Python host from
//! `gpui-python-runtime` (`bin/showcase.rs`, included by path exactly
//! like the desktop `gpui-python-host` binary does).
//!
//! APK contract (assembled by `scripts/stage-android-resources.sh`):
//! - `assets/python/` — `CPython` home (`lib/python3.15` stdlib).
//! - `assets/app/main_app.py` — the Python app entry (`build_app()`/`app`).
//! - `assets/app/gpui_toolkit/` — toolkit package incl. `_native.abi3.so`.
//! - `assets/gpui_bundle_manifest.txt` — one relative path per line for
//!   every file under `python/` and `app/` (asset extraction worklist).
//! - `jniLibs/arm64-v8a/` — this library plus `libpython3.15.so` and the
//!   `lib*_python.so` support libraries it depends on.

// Rust guideline compliant 2026-10-09

#[cfg(any(target_os = "android", test))]
use std::path::{Component, Path};

/// FNV-1a over the manifest bytes; identifies one exact bundle build.
#[cfg(any(target_os = "android", test))]
pub(crate) fn manifest_hash(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Validates a relative path from `gpui_bundle_manifest.txt`, rejecting any
/// empty entry, NUL byte, rooted/prefixed path, or `..` traversal component so
/// extraction can never escape `bundle_root`.
#[cfg(any(target_os = "android", test))]
pub(crate) fn validate_manifest_rel_path(relative: &str) -> Result<&Path, String> {
    if relative.is_empty() {
        return Err("empty asset path in manifest".to_string());
    }
    if relative.contains('\0') || relative.contains('\\') {
        return Err(format!("invalid character in manifest path: {relative}"));
    }
    if relative
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(format!("unsafe or unnormalized segment in manifest path: {relative}"));
    }
    let path = Path::new(relative);
    let mut saw_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => saw_normal = true,
            Component::CurDir => {
                return Err(format!("dot segment not allowed in manifest path: {relative}"));
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("unsafe traversal path in manifest: {relative}"));
            }
        }
    }
    if !saw_normal {
        return Err(format!("manifest path resolves to no file: {relative}"));
    }
    Ok(path)
}

/// Removes previous `app/` and `python/` trees plus the bundle marker before
/// extracting an updated APK bundle so deleted modules cannot linger on disk.
#[cfg(any(target_os = "android", test))]
pub(crate) fn purge_stale_bundle_dirs(root: &Path) -> Result<(), String> {
    let marker = root.join(".gpui_bundle_hash");
    if marker.exists() {
        std::fs::remove_file(&marker)
            .map_err(|error| format!("remove {}: {error}", marker.display()))?;
    }
    for subdir in ["app", "python"] {
        let dir = root.join(subdir);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .map_err(|error| format!("remove stale {}: {error}", dir.display()))?;
        }
    }
    Ok(())
}

/// The shared GPUI host for Python-authored apps, reused verbatim from
/// the desktop host binary so mobile and desktop render identically.
#[cfg(target_os = "android")]
#[path = "../../../bin/showcase.rs"]
mod showcase;

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::CString;
    use std::io::Read;
    use std::path::Path;
    use std::sync::Once;

    use android_activity::AndroidApp;
    use gpui::App;

    use crate::{manifest_hash, purge_stale_bundle_dirs, validate_manifest_rel_path};

    static INIT_PYTHON_ENV: Once = Once::new();

    fn read_asset(app: &AndroidApp, name: &str) -> Option<Vec<u8>> {
        let filename = CString::new(name).ok()?;
        let mut asset = app.asset_manager().open(&filename)?;
        let mut contents = Vec::new();
        asset.read_to_end(&mut contents).ok()?;
        Some(contents)
    }

    /// Extracts `python/` and `app/` assets under `root`, once per build.
    ///
    /// Re-extraction is keyed by a marker file holding the manifest hash,
    /// so app upgrades with changed assets refresh the tree cleanly while
    /// normal launches skip straight to interpreter startup.
    fn extract_bundle(app: &AndroidApp, root: &Path) -> Result<(), String> {
        let manifest = read_asset(app, "gpui_bundle_manifest.txt")
            .ok_or("missing gpui_bundle_manifest.txt asset")?;
        let marker = root.join(".gpui_bundle_hash");
        let expected = manifest_hash(&manifest);
        if std::fs::read_to_string(&marker).is_ok_and(|stored| stored == expected)
            && root.join("app/main_app.py").is_file()
        {
            return Ok(());
        }

        let manifest_str = String::from_utf8(manifest)
            .map_err(|error| format!("non-UTF8 gpui_bundle_manifest.txt: {error}"))?;
        let mut entries = Vec::new();
        for line in manifest_str.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let rel_path = validate_manifest_rel_path(trimmed)?;
            entries.push((trimmed, rel_path));
        }

        purge_stale_bundle_dirs(root)?;

        let asset_manager = app.asset_manager();
        for (relative, rel_path) in entries {
            let filename = CString::new(relative)
                .map_err(|_| format!("NUL byte in manifest path: {relative}"))?;
            let mut asset = asset_manager
                .open(&filename)
                .ok_or_else(|| format!("missing bundled asset: {relative}"))?;
            let destination = root.join(rel_path);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("create {}: {error}", parent.display()))?;
            }
            let mut file = std::fs::File::create(&destination)
                .map_err(|error| format!("create {}: {error}", destination.display()))?;
            std::io::copy(&mut asset, &mut file)
                .map_err(|error| format!("extract {relative}: {error}"))?;
        }
        std::fs::write(&marker, &expected)
            .map_err(|error| format!("write bundle marker: {error}"))?;
        Ok(())
    }

    /// FFI panic guard, mirroring `gpui-python-mobile-ios` so a Rust panic
    /// never unwinds across the Android native ABI.
    fn ffi_guard<F, R>(f: F) -> R
    where
        F: FnOnce() -> R + std::panic::UnwindSafe,
        R: Default,
    {
        match std::panic::catch_unwind(f) {
            Ok(result) => result,
            Err(_) => {
                log::error!("[Android] FFI call panicked; returning default");
                R::default()
            }
        }
    }

    #[unsafe(no_mangle)]
    pub fn android_main(app: AndroidApp) {
        ffi_guard(std::panic::AssertUnwindSafe(move || {
            android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(log::LevelFilter::Info)
                    .with_tag("gpui-python-mobile"),
            );
            gpui_android::android::jni::install_panic_hook();

            let Some(internal) = app.internal_data_path() else {
                log::error!("android_main: internal_data_path() returned None");
                return;
            };
            let bundle_root = internal.join("gpui-python-bundle");
            if let Err(error) = std::fs::create_dir_all(&bundle_root) {
                log::error!(
                    "android_main: cannot create {}: {error}",
                    bundle_root.display()
                );
                return;
            }
            if let Err(error) = extract_bundle(&app, &bundle_root) {
                log::error!("android_main: bundle extraction failed: {error}");
                return;
            }
            let script = bundle_root.join("app/main_app.py");
            let python_paths = vec![bundle_root.join("app")];

            // Point CPython at the extracted home once per process before the
            // interpreter or GPUI background threads exist; recreated activities
            // reuse the already-running process environment without racing `set_var`.
            let python_home = bundle_root.join("python");
            let data_dir = internal.clone();
            INIT_PYTHON_ENV.call_once(move || {
                // SAFETY: Executed at most once on the initial `android_main` entry
                // before GPUI worker threads or the CPython session thread spawn.
                unsafe {
                    std::env::set_var("PYTHONHOME", python_home);
                    std::env::set_var("PYTHONDONTWRITEBYTECODE", "1");
                    std::env::set_var("GPUI_TOOLKIT_DATA_DIR", data_dir);
                }
            });

            // GPUI runs on the first android_main call only; recreated
            // activities hand their surface to it and state is preserved.
            gpui_android::run_android_app(app, move |cx: &mut App| {
                crate::showcase::run_embedded_app(cx, script.clone(), python_paths.clone());
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{manifest_hash, purge_stale_bundle_dirs, validate_manifest_rel_path};
    use std::path::Path;

    #[test]
    fn manifest_path_validator_rejects_traversal_and_roots() {
        assert_eq!(
            validate_manifest_rel_path("app/main_app.py").unwrap(),
            Path::new("app/main_app.py")
        );
        assert_eq!(
            validate_manifest_rel_path("python/lib/python3.15/os.py").unwrap(),
            Path::new("python/lib/python3.15/os.py")
        );

        for bad in [
            "",
            "/etc/passwd",
            "../escape.py",
            "app/../../escape.py",
            "./app/main_app.py",
            "app/./main_app.py",
            "app\\main_app.py",
            "app/main\0.py",
        ] {
            assert!(
                validate_manifest_rel_path(bad).is_err(),
                "expected manifest validator to reject {bad:?}"
            );
        }
    }

    #[test]
    fn purge_stale_bundle_dirs_cleans_removed_files_and_marker() {
        let tmp = std::env::temp_dir().join(format!(
            "gpui-mobile-bundle-test-{}-{}",
            std::process::id(),
            manifest_hash(b"seed")
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("app/old_pkg")).unwrap();
        std::fs::create_dir_all(tmp.join("python/lib")).unwrap();
        std::fs::write(tmp.join("app/old_pkg/stale.py"), b"stale = 1").unwrap();
        std::fs::write(tmp.join(".gpui_bundle_hash"), b"deadbeef").unwrap();

        purge_stale_bundle_dirs(&tmp).unwrap();

        assert!(!tmp.join("app").exists());
        assert!(!tmp.join("python").exists());
        assert!(!tmp.join(".gpui_bundle_hash").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
