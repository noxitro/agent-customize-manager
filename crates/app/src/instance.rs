//! Single-instance handling.
//!
//! * `~/.acm/server.lock` is held with an exclusive OS file lock for the lifetime
//!   of the serving process. The OS drops the lock when the process dies, so a
//!   crashed instance never blocks a new one.
//! * `~/.acm/server.json` holds `{pid, port, relaunch_secret}` of the owner. A second
//!   launch that cannot take the lock reads it and asks the owner for a fresh
//!   launch code through `POST /api/internal/launch-code`.
//!
//! A `server.json` left behind by a dead process is stale: whoever gets the lock
//! overwrites it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use acm_core::paths::Paths;
use serde::{Deserialize, Serialize};

use crate::rawhttp;
use crate::server::{LAUNCH_CODE_PATH, RELAUNCH_HEADER};

/// Contents of `~/.acm/server.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub pid: u32,
    pub port: u16,
    pub relaunch_secret: String,
}

/// Held by the process that serves. Dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    paths: Paths,
}

/// Tries to become the serving instance. `Ok(None)` means another live process
/// holds the lock.
pub fn try_acquire(paths: &Paths) -> io::Result<Option<InstanceLock>> {
    paths.ensure_state_dir()?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.server_lock())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(InstanceLock {
            _file: file,
            paths: paths.clone(),
        })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

impl InstanceLock {
    /// Atomically writes `server.json` (temp file, then rename over).
    pub fn write_info(&self, info: &ServerInfo) -> io::Result<()> {
        let target = self.paths.server_json();
        let tmp = target.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(info).map_err(io::Error::other)?;
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, &target)
    }

    /// Removes `server.json` if it still describes `pid` (clean shutdown).
    pub fn remove_info(&self, pid: u32) -> io::Result<()> {
        let path = self.paths.server_json();
        match read_info_file(&path) {
            Ok(Some(info)) if info.pid == pid => std::fs::remove_file(path),
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Reads `server.json`; `Ok(None)` if it does not exist.
pub fn read_info(paths: &Paths) -> io::Result<Option<ServerInfo>> {
    read_info_file(&paths.server_json())
}

fn read_info_file(path: &Path) -> io::Result<Option<ServerInfo>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Asks the instance described by `info` for a fresh launch code.
pub async fn request_launch_code(info: &ServerInfo, timeout: Duration) -> io::Result<String> {
    let req = rawhttp::Request::new("POST", LAUNCH_CODE_PATH, info.port)
        .header(RELAUNCH_HEADER, info.relaunch_secret.clone());
    let res = rawhttp::send(info.port, &req, timeout).await?;
    if res.status != 200 {
        return Err(io::Error::other(format!(
            "起動中の acm が要求を拒否しました(HTTP {})",
            res.status
        )));
    }
    #[derive(Deserialize)]
    struct CodeBody {
        code: String,
    }
    let body: CodeBody = serde_json::from_slice(&res.body)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(body.code)
}

/// Gets `(port, code)` from the running instance, retrying while it starts up
/// (the lock is taken before `server.json` is written).
pub async fn ask_running_instance(paths: &Paths, wait: Duration) -> io::Result<(u16, String)> {
    let deadline = Instant::now() + wait;
    let mut last_err = io::Error::other("起動中の acm の情報がありません");
    loop {
        match read_info(paths) {
            Ok(Some(info)) => match request_launch_code(&info, Duration::from_secs(2)).await {
                Ok(code) => return Ok((info.port, code)),
                Err(e) => last_err = e,
            },
            Ok(None) => {}
            Err(e) => last_err = e,
        }
        if Instant::now() >= deadline {
            return Err(last_err);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_exclusive_and_released_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let first = try_acquire(&paths).unwrap().expect("first acquires");
        assert!(
            try_acquire(&paths).unwrap().is_none(),
            "second must not acquire"
        );
        drop(first);
        assert!(try_acquire(&paths).unwrap().is_some(), "released on drop");
    }

    #[test]
    fn info_round_trip_and_owner_only_removal() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let lock = try_acquire(&paths).unwrap().unwrap();
        assert_eq!(read_info(&paths).unwrap(), None);
        let info = ServerInfo {
            pid: 42,
            port: 1234,
            relaunch_secret: "s".into(),
        };
        lock.write_info(&info).unwrap();
        assert_eq!(read_info(&paths).unwrap(), Some(info));
        lock.remove_info(7).unwrap();
        assert!(paths.server_json().exists(), "other pid must not remove");
        lock.remove_info(42).unwrap();
        assert!(!paths.server_json().exists());
    }

    #[test]
    fn stale_info_is_overwritten_by_new_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        paths.ensure_state_dir().unwrap();
        std::fs::write(
            paths.server_json(),
            br#"{"pid":1,"port":1,"relaunch_secret":"old"}"#,
        )
        .unwrap();
        // No process holds the lock, so the file is stale and we take over.
        let lock = try_acquire(&paths).unwrap().expect("takes over");
        let info = ServerInfo {
            pid: 2,
            port: 2,
            relaunch_secret: "new".into(),
        };
        lock.write_info(&info).unwrap();
        assert_eq!(read_info(&paths).unwrap(), Some(info));
    }

    #[test]
    fn corrupt_info_is_an_error_not_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        paths.ensure_state_dir().unwrap();
        std::fs::write(paths.server_json(), b"not json").unwrap();
        assert!(read_info(&paths).is_err());
    }
}
