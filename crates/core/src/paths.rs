//! Path table for acm.
//!
//! Every path acm touches is derived from a single "home" root. The root is the
//! user's home directory, or the value of the `ACM_HOME` environment variable when
//! it is set and non-empty. Tests point `ACM_HOME` (or [`Paths::from_home`]) at a
//! temporary fake home so that nothing in the real profile is read or written.
//!
//! Harness-specific paths (Claude Code, Copilot, ...) will be added here in P2.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Environment variable that replaces the home root for all paths.
pub const ACM_HOME_ENV: &str = "ACM_HOME";

/// Name of the state directory under the home root.
pub const STATE_DIR_NAME: &str = ".acm";

#[derive(Debug, thiserror::Error)]
pub enum PathsError {
    #[error("ホームディレクトリが見つかりません(ACM_HOME も未設定です)")]
    NoHome,
}

/// Resolved path table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
}

impl Paths {
    /// Resolves the home root from `ACM_HOME`, falling back to the OS home dir.
    pub fn resolve() -> Result<Self, PathsError> {
        Self::resolve_with(std::env::var_os(ACM_HOME_ENV), std::env::home_dir)
    }

    /// Testable core of [`Paths::resolve`]: `acm_home` is the raw value of
    /// `ACM_HOME`, `os_home` supplies the OS home directory.
    pub fn resolve_with(
        acm_home: Option<OsString>,
        os_home: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Self, PathsError> {
        if let Some(value) = acm_home.filter(|v| !v.is_empty()) {
            return Ok(Self::from_home(PathBuf::from(value)));
        }
        os_home()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Self::from_home)
            .ok_or(PathsError::NoHome)
    }

    /// Builds the table from an explicit home root.
    pub fn from_home(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    /// Home root (`~`, or `ACM_HOME`).
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `~/.acm`: lock, server state, logs, later cache/backups/disabled.
    pub fn state_dir(&self) -> PathBuf {
        self.home.join(STATE_DIR_NAME)
    }

    /// `~/.acm/server.json`: `{pid, port, relaunch_secret}` of the running instance.
    pub fn server_json(&self) -> PathBuf {
        self.state_dir().join("server.json")
    }

    /// `~/.acm/server.lock`: OS file lock held by the running instance.
    pub fn server_lock(&self) -> PathBuf {
        self.state_dir().join("server.lock")
    }

    /// `~/.acm/acm.log`: log file used by release builds.
    pub fn log_file(&self) -> PathBuf {
        self.state_dir().join("acm.log")
    }

    /// Creates `~/.acm` if it does not exist.
    pub fn ensure_state_dir(&self) -> std::io::Result<PathBuf> {
        let dir = self.state_dir();
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acm_home_overrides_os_home() {
        let p =
            Paths::resolve_with(Some("fake-home".into()), || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("fake-home"));
        assert_eq!(p.state_dir(), Path::new("fake-home").join(".acm"));
        assert_eq!(
            p.server_json(),
            Path::new("fake-home").join(".acm").join("server.json")
        );
        assert_eq!(
            p.log_file(),
            Path::new("fake-home").join(".acm").join("acm.log")
        );
    }

    #[test]
    fn empty_acm_home_falls_back_to_os_home() {
        let p = Paths::resolve_with(Some("".into()), || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("real"));
    }

    #[test]
    fn unset_acm_home_uses_os_home() {
        let p = Paths::resolve_with(None, || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("real"));
    }

    #[test]
    fn no_home_is_an_error() {
        assert!(matches!(
            Paths::resolve_with(None, || None),
            Err(PathsError::NoHome)
        ));
    }

    #[test]
    fn ensure_state_dir_creates_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::from_home(tmp.path());
        let dir = p.ensure_state_dir().unwrap();
        assert!(dir.is_dir());
        assert_eq!(dir, tmp.path().join(".acm"));
    }
}
