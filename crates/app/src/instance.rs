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
//! deletes it at once (so no second launch sends the relaunch secret to an old
//! port in the meantime) and later writes its own.
//!
//! A second launch keeps trying to take the lock while it waits for the owner:
//! an owner that is shutting down (listener closed, lock still held) releases
//! the lock soon, and the newcomer then serves instead of failing.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use acm_core::paths::Paths;
use acm_core::text;
use acm_core::text::Text;
use serde::{Deserialize, Serialize};

use crate::rawhttp::{self, HttpError};
use crate::server::{LAUNCH_CODE_PATH, RELAUNCH_HEADER, SHOW_PATH};

/// Why a second launch got no launch code from the running acm.
#[derive(Debug, thiserror::Error)]
pub enum RelaunchError {
    /// Another process holds the lock, but `server.json` never appeared.
    NoInfo,
    /// The running acm answered with this HTTP status.
    Refused(u16),
    /// The answer was not a launch code.
    BadCode,
    /// The request failed.
    Http(HttpError),
    /// The lock or `server.json` could not be used, or the answer was not
    /// JSON.
    Io(io::Error),
}

impl RelaunchError {
    /// The headline (what the OS said is in [`RelaunchError::detail`]).
    pub fn text(&self) -> Text {
        match self {
            RelaunchError::NoInfo => text!(
                "起動中の acm に接続できませんでした: 起動中の acm の情報がありません",
                "Could not reach the running acm: it has left no details to connect to",
            ),
            RelaunchError::Refused(status) => text!(
                "起動中の acm に接続できませんでした: 起動中の acm が要求を拒否しました(HTTP {status})",
                "Could not reach the running acm: it refused the request (HTTP {status})",
                status = status,
            ),
            RelaunchError::BadCode => text!(
                "起動中の acm に接続できませんでした: 起動中の acm から不正な起動コードを受け取りました",
                "Could not reach the running acm: it sent an invalid launch code",
            ),
            RelaunchError::Http(HttpError::Proto(p)) => text!(
                "起動中の acm に接続できませんでした: {why}",
                "Could not reach the running acm: {why}",
                why = p.text(),
            ),
            RelaunchError::Http(HttpError::Io(_)) | RelaunchError::Io(_) => text!(
                "起動中の acm に接続できませんでした",
                "Could not reach the running acm",
            ),
        }
    }

    /// What the OS said, in the OS's language (not translated).
    pub fn detail(&self) -> Option<String> {
        match self {
            RelaunchError::Http(HttpError::Io(e)) | RelaunchError::Io(e) => Some(e.to_string()),
            _ => None,
        }
    }
}

/// Japanese (the logs and the tests).
impl fmt::Display for RelaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text().ja())?;
        match self.detail() {
            Some(d) => write!(f, ": {d}"),
            None => Ok(()),
        }
    }
}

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
        Ok(()) => {
            // Any server.json now is stale: its writer no longer holds the lock.
            match std::fs::remove_file(paths.server_json()) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            Ok(Some(InstanceLock {
                _file: file,
                paths: paths.clone(),
            }))
        }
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
pub async fn request_launch_code(
    info: &ServerInfo,
    timeout: Duration,
) -> Result<String, RelaunchError> {
    let req = rawhttp::Request::new("POST", LAUNCH_CODE_PATH, info.port)
        .header(RELAUNCH_HEADER, info.relaunch_secret.clone());
    let res = rawhttp::send(info.port, &req, timeout)
        .await
        .map_err(RelaunchError::Http)?;
    if res.status != 200 {
        return Err(RelaunchError::Refused(res.status));
    }
    #[derive(Deserialize)]
    struct CodeBody {
        code: String,
    }
    let body: CodeBody = serde_json::from_slice(&res.body)
        .map_err(|e| RelaunchError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    Ok(body.code)
}

/// Asks the instance described by `info` to bring its window to the front.
/// `false`: it has no window, or did not answer.
pub async fn request_show(info: &ServerInfo, timeout: Duration) -> bool {
    #[derive(Deserialize)]
    struct Shown {
        shown: bool,
    }
    let req = rawhttp::Request::new("POST", SHOW_PATH, info.port)
        .header(RELAUNCH_HEADER, info.relaunch_secret.clone());
    match rawhttp::send(info.port, &req, timeout).await {
        Ok(res) if res.status == 200 => {
            serde_json::from_slice::<Shown>(&res.body).is_ok_and(|s| s.shown)
        }
        _ => false,
    }
}

/// `true` for a launch code as issued by [`crate::auth::random_token`]
/// (64 lower-case hex digits).
pub fn is_launch_code(code: &str) -> bool {
    code.len() == 64
        && code
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Result of [`acquire_or_ask`].
#[derive(Debug)]
pub enum Launch {
    /// This process took the lock and must serve. Boxed: the lock carries
    /// the whole path table.
    Serve(Box<InstanceLock>),
    /// Another instance is serving and issued a launch code.
    Running { port: u16, code: String },
}

/// Becomes the serving instance, or gets `(port, code)` from the running one.
///
/// While waiting it retries both: the owner may still be starting (lock taken,
/// `server.json` not yet written) or shutting down (listener closed, lock not
/// yet released). Gives up after `wait`.
pub async fn acquire_or_ask(paths: &Paths, wait: Duration) -> Result<Launch, RelaunchError> {
    let deadline = Instant::now() + wait;
    let mut last_err = RelaunchError::NoInfo;
    loop {
        if let Some(lock) = try_acquire(paths).map_err(RelaunchError::Io)? {
            return Ok(Launch::Serve(Box::new(lock)));
        }
        match read_info(paths) {
            Ok(Some(info)) => match request_launch_code(&info, Duration::from_secs(2)).await {
                Ok(code) if is_launch_code(&code) => {
                    return Ok(Launch::Running {
                        port: info.port,
                        code,
                    });
                }
                Ok(_) => last_err = RelaunchError::BadCode,
                Err(e) => last_err = e,
            },
            Ok(None) => {}
            Err(e) => last_err = RelaunchError::Io(e),
        }
        if Instant::now() >= deadline {
            return Err(last_err);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every variant, with no wildcard: a new variant must be added here.
    fn index(e: &RelaunchError) -> usize {
        match e {
            RelaunchError::NoInfo => 0,
            RelaunchError::Refused(_) => 1,
            RelaunchError::BadCode => 2,
            RelaunchError::Http(_) => 3,
            RelaunchError::Io(_) => 4,
        }
    }
    const VARIANTS: usize = 5;

    /// A sample of each variant (and of each way a request fails).
    pub(crate) fn samples() -> Vec<RelaunchError> {
        let mut v = vec![
            RelaunchError::NoInfo,
            RelaunchError::Refused(401),
            RelaunchError::BadCode,
            RelaunchError::Http(HttpError::Io(io::Error::other("refused"))),
            RelaunchError::Io(io::Error::other("denied")),
        ];
        v.extend(
            crate::rawhttp::tests::samples()
                .into_iter()
                .map(|p| RelaunchError::Http(HttpError::Proto(p))),
        );
        v
    }

    #[test]
    fn every_relaunch_error_has_english() {
        let samples = samples();
        let mut seen: Vec<usize> = samples.iter().map(index).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, (0..VARIANTS).collect::<Vec<_>>());
        for e in &samples {
            crate::tests::assert_english(&e.text(), &format!("{e:?}"));
        }
    }

    #[test]
    fn relaunch_errors_read_as_before_in_japanese() {
        assert_eq!(
            RelaunchError::Refused(401).to_string(),
            "起動中の acm に接続できませんでした: 起動中の acm が要求を拒否しました(HTTP 401)"
        );
        assert_eq!(
            RelaunchError::Http(HttpError::Proto(rawhttp::ProtoError::NoResponse)).to_string(),
            "起動中の acm に接続できませんでした: 応答がありません"
        );
        let e = RelaunchError::Io(io::Error::other("denied"));
        assert_eq!(e.to_string(), "起動中の acm に接続できませんでした: denied");
        assert_eq!(e.detail().as_deref(), Some("denied"));
        assert_eq!(e.text().en(), "Could not reach the running acm");
        assert_eq!(RelaunchError::BadCode.detail(), None);
    }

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
    fn acquiring_the_lock_removes_stale_info_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        paths.ensure_state_dir().unwrap();
        std::fs::write(
            paths.server_json(),
            br#"{"pid":1,"port":1,"relaunch_secret":"old"}"#,
        )
        .unwrap();
        let _lock = try_acquire(&paths).unwrap().expect("takes over");
        assert!(!paths.server_json().exists());
    }

    #[test]
    fn a_waiting_launch_does_not_remove_the_owners_info() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let owner = try_acquire(&paths).unwrap().unwrap();
        let info = ServerInfo {
            pid: 3,
            port: 3,
            relaunch_secret: "s".into(),
        };
        owner.write_info(&info).unwrap();
        assert!(try_acquire(&paths).unwrap().is_none());
        assert_eq!(read_info(&paths).unwrap(), Some(info));
    }

    #[tokio::test]
    async fn waits_for_a_shutting_down_owner_and_takes_over() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        // The owner holds the lock but no longer answers (no server.json).
        let owner = try_acquire(&paths).unwrap().unwrap();
        let releaser = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            drop(owner);
        });
        let started = Instant::now();
        let launch = acquire_or_ask(&paths, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(matches!(launch, Launch::Serve(_)));
        assert!(started.elapsed() < Duration::from_secs(3));
        releaser.await.unwrap();
    }

    #[tokio::test]
    async fn gives_up_after_the_wait() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let _owner = try_acquire(&paths).unwrap().unwrap();
        let r = acquire_or_ask(&paths, Duration::from_millis(300)).await;
        assert!(matches!(r, Err(RelaunchError::NoInfo)), "{r:?}");
    }

    #[test]
    fn launch_code_format() {
        assert!(is_launch_code(&"a1".repeat(32)));
        assert!(!is_launch_code(&"A1".repeat(32)));
        assert!(!is_launch_code("abc"));
        assert!(!is_launch_code(&format!("{}&x=1", "a".repeat(60))));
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
