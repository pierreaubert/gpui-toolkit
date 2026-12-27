//! Atomic file replacement for CLI write sites.
//!
//! `std::fs::write` truncates the target before writing, so a crash
//! or power loss mid-write destroys the previous content -- for
//! `init` that is the user's own AGENTS.md. Writing to a sibling
//! temp file, syncing, and renaming makes the swap atomic on every
//! supported platform (rename replaces the destination).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `contents` to `path` atomically (temp sibling + rename).
///
/// On failure the previous content of `path` (if any) is untouched
/// and the temp file is removed on a best-effort basis.
pub(crate) fn write_atomic(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    let temp = temp_sibling(path);
    let result = (|temp: &Path| -> std::io::Result<()> {
        let mut file = std::fs::File::create(temp)?;
        file.write_all(contents.as_ref())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(temp, path)
    })(&temp);
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Copy `from` to `path` atomically (stream to temp sibling, then rename).
pub(crate) fn copy_atomic(from: &Path, path: &Path) -> std::io::Result<()> {
    let temp = temp_sibling(path);
    let result = (|temp: &Path| -> std::io::Result<()> {
        std::fs::copy(from, temp)?;
        std::fs::rename(temp, path)
    })(&temp);
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn temp_sibling(path: &Path) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().map_or_else(
        || "gpui-toolkit".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    name.push_str(&format!(".tmp-{}-{seq}", std::process::id()));
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(format!(".{name}")),
        _ => PathBuf::from(format!(".{name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_creates_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("AGENTS.md");
        write_atomic(&path, "first").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        write_atomic(&path, "second, longer content").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "second, longer content"
        );
        // No temp residue next to the target.
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("AGENTS.md")]);
    }

    #[test]
    fn write_atomic_failure_keeps_previous_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing-dir").join("AGENTS.md");
        assert!(write_atomic(&path, "nope").is_err());
        assert!(!path.exists());
    }

    #[test]
    fn temp_sibling_names_are_unique_within_process() {
        let path = Path::new("/tmp/AGENTS.md");
        let first = temp_sibling(path);
        let second = temp_sibling(path);
        assert_ne!(first, second);
    }
}
