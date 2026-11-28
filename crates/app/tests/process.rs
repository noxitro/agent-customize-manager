//! Tests that run the real `acm` binary with `--no-browser` and a temporary
//! `ACM_HOME`: single instance, stale state takeover, shutdown, idle stop and
//! the language of a failed launch. `ACM_LANG=ja` unless a test says
//! otherwise, so that the Windows display language does not matter.

mod common;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use acm_app::instance::{ServerInfo, read_info};
use acm_app::lang::ACM_LANG_ENV;
use acm_app::rawhttp::Request;
use acm_core::paths::Paths;
use acm_core::text::has_japanese;
use common::{json, login, send};

const WAIT: Duration = Duration::from_secs(20);

struct Launched {
    child: Child,
    port: u16,
    code: String,
    /// Remaining stderr lines arrive here.
    _lines: mpsc::Receiver<String>,
}

impl Drop for Launched {
    /// Never leave an acm process behind when a test fails midway.
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn command(home: &Path, extra: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acm"));
    cmd.arg("--no-browser")
        .args(extra)
        .env("ACM_HOME", home)
        .env(ACM_LANG_ENV, "ja")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd
}

/// Parses `URL: http://127.0.0.1:<port>/?code=<code>`.
fn parse_url_line(line: &str) -> Option<(u16, String)> {
    let rest = line.strip_prefix("URL: http://127.0.0.1:")?;
    let (port, code) = rest.split_once("/?code=")?;
    Some((port.parse().ok()?, code.trim().to_string()))
}

/// Spawns acm and waits until it prints its URL.
fn launch(home: &Path, extra: &[&str]) -> Launched {
    let mut child = command(home, extra).spawn().expect("spawn acm");
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => {
                if let Some((port, code)) = parse_url_line(&line) {
                    return Launched {
                        child,
                        port,
                        code,
                        _lines: rx,
                    };
                }
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("acm printed no URL in time");
            }
        }
    }
}

fn wait_exit(child: &mut Child, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("acm did not exit within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test]
async fn second_launch_reuses_first_instance_then_shutdown_cleans_up() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(home.path());
    let mut first = launch(home.path(), &[]);
    let port = first.port;

    let info = read_info(&paths).unwrap().expect("server.json written");
    assert_eq!(info.port, port);
    assert_eq!(info.pid, first.child.id());

    // Second launch: hands over a fresh code for the same port and exits.
    let output = command(home.path(), &[]).output().expect("second launch");
    assert!(output.status.success(), "second launch failed: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (port2, code2) = stderr
        .lines()
        .find_map(parse_url_line)
        .unwrap_or_else(|| panic!("no URL from second launch: {stderr}"));
    assert_eq!(port2, port, "must reuse the running server");
    assert_ne!(code2, first.code);
    assert!(
        first.child.try_wait().unwrap().is_none(),
        "first still running"
    );

    // Both codes redeem once.
    let cookie = login(port, &code2).await;
    let _ = login(port, &first.code).await;
    let res = send(
        port,
        Request::new("GET", "/api/health", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);
    assert_eq!(json(&res)["ok"], true);

    let res = send(
        port,
        Request::new("POST", "/api/shutdown", port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 200);
    let status = wait_exit(&mut first.child, WAIT);
    assert!(status.success(), "exit status {status:?}");
    assert!(
        !paths.server_json().exists(),
        "server.json removed on clean shutdown"
    );
}

#[tokio::test]
async fn stale_state_file_is_taken_over() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(home.path());
    paths.ensure_state_dir().unwrap();
    // A dead instance: nothing listens on this port and nobody holds the lock.
    let dead_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let stale = ServerInfo {
        pid: u32::MAX,
        port: dead_port,
        relaunch_secret: "stale".into(),
    };
    std::fs::write(paths.server_json(), serde_json::to_vec(&stale).unwrap()).unwrap();

    let mut launched = launch(home.path(), &[]);
    let info = read_info(&paths).unwrap().unwrap();
    assert_eq!(info.pid, launched.child.id());
    assert_eq!(info.port, launched.port);
    assert_ne!(info.relaunch_secret, "stale");

    let cookie = login(launched.port, &launched.code).await;
    let res = send(
        launched.port,
        Request::new("POST", "/api/shutdown", launched.port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 200);
    assert!(wait_exit(&mut launched.child, WAIT).success());
}

#[test]
fn idle_timeout_flag_stops_the_process() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(home.path());
    let mut launched = launch(home.path(), &["--idle-timeout-secs", "1"]);
    let status = wait_exit(&mut launched.child, WAIT);
    assert!(status.success(), "exit status {status:?}");
    assert!(!paths.server_json().exists());
}

#[test]
fn bad_arguments_fail() {
    let home = tempfile::tempdir().unwrap();
    let output = command(home.path(), &["--bogus"]).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("不明な引数です"));
}

/// Runs `acm --bogus` and returns its stderr.
fn bogus(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn bad_arguments_in_english() {
    let home = tempfile::tempdir().unwrap();
    let stderr = bogus(command(home.path(), &["--bogus"]).env(ACM_LANG_ENV, "en"));
    assert!(
        stderr.contains("acm: Unknown argument: --bogus\nUsage: acm [--no-browser]"),
        "{stderr}"
    );
    assert!(!has_japanese(&stderr), "{stderr}");
}

/// Both languages are saved in turn: one of them is not the OS's, so the
/// launch is seen to read the saved one whatever the display language is.
#[test]
fn the_saved_language_is_used_and_acm_lang_wins_over_it() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(home.path());
    paths.ensure_state_dir().unwrap();
    let english = |s: &str| s.contains("Unknown argument: --bogus") && !has_japanese(s);
    let japanese = |s: &str| s.contains("不明な引数です: --bogus");

    let en: &[u8] = br#"{"version":1,"lang":"en"}"#;
    std::fs::write(paths.prefs_json(), en).unwrap();
    let saved = bogus(command(home.path(), &["--bogus"]).env_remove(ACM_LANG_ENV));
    assert!(english(&saved), "{saved}");
    let forced = bogus(&mut command(home.path(), &["--bogus"]));
    assert!(japanese(&forced), "{forced}");
    // Deciding the language only reads.
    assert_eq!(std::fs::read(paths.prefs_json()).unwrap(), en);

    let ja: &[u8] = br#"{"version":1,"lang":"ja"}"#;
    std::fs::write(paths.prefs_json(), ja).unwrap();
    let saved = bogus(command(home.path(), &["--bogus"]).env_remove(ACM_LANG_ENV));
    assert!(japanese(&saved), "{saved}");
    let forced = bogus(command(home.path(), &["--bogus"]).env(ACM_LANG_ENV, "en"));
    assert!(english(&forced), "{forced}");
    assert_eq!(std::fs::read(paths.prefs_json()).unwrap(), ja);
}

#[test]
fn deciding_the_language_creates_nothing() {
    // `ACM_HOME` points at a folder that is not there. Without `ACM_LANG`
    // the launch looks for a saved language there (none) and falls back
    // to the OS's; the language itself is not checked. The folder is not
    // made either way.
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("missing");
    let stderr = bogus(command(&home, &["--bogus"]).env_remove(ACM_LANG_ENV));
    assert!(stderr.contains("--bogus"), "{stderr}");
    assert!(!home.exists());
    // With `ACM_LANG`, it decides and nothing is looked for.
    let stderr = bogus(command(&home, &["--bogus"]).env(ACM_LANG_ENV, "en"));
    assert!(stderr.contains("Unknown argument: --bogus"), "{stderr}");
    assert!(!home.exists());
}
