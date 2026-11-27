//! Small helpers for the files acm writes itself (`~/.acm/...`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A temporary name next to `path`, made from its file name:
/// `.<name>.acm-<pid>-<n>.tmp`. The process id and a counter keep two
/// writers (in this process or another acm) from sharing one.
pub fn temp_path(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(
        ".{name}.acm-{}-{}.tmp",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes `bytes` to `path` so that a reader sees the old file or the new
/// one, never half of it: a new temporary file in the same folder
/// ([`temp_path`]), written and flushed to the disk, then renamed over
/// `path`. The temporary file is removed when any step fails. The folder
/// must exist.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = temp_path(path);
    let written = (|| {
        let mut f = std::fs::File::create_new(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn writes_and_replaces_without_leaving_a_temporary_file() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("prefs.json");
        write_atomic(&f, b"{}").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"{}");
        write_atomic(&f, b"{\"lang\":\"en\"}").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"{\"lang\":\"en\"}");
        assert_eq!(names(tmp.path()), vec!["prefs.json".to_string()]);
    }

    #[test]
    fn a_missing_folder_fails_and_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("missing").join("manifest.json");
        assert!(write_atomic(&f, b"x").is_err());
        assert!(names(tmp.path()).is_empty());
    }

    #[test]
    fn the_temporary_name_comes_from_the_target() {
        let a = temp_path(Path::new("dir/manifest.json"));
        let b = temp_path(Path::new("dir/manifest.json"));
        assert_ne!(a, b);
        assert_eq!(a.parent(), Some(Path::new("dir")));
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with(".manifest.json.acm-"), "{name}");
        assert!(name.ends_with(".tmp"), "{name}");
    }
}
