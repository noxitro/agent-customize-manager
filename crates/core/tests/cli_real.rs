//! The real `claude`, `copilot` and `codex` CLIs, pointed at a fake home.
//! These run only when chosen with `ACM_TEST_REAL_CLI=1`; a plain
//! `cargo test` never starts them (the stand-ins of `cli_plugins.rs`,
//! `cli_update.rs` and `cli_market.rs` cover the same steps). `codex` is
//! taken from `PATH`; a debug test run may name the folder of another one in
//! `ACM_TEST_CODEX_DIR` (stage M's decision M1), and without either its
//! test is skipped.
//!
//! How they are kept away from the person's own files and accounts:
//!
//! - acm starts them with an emptied environment and every place they keep
//!   settings under a fake home (`CLAUDE_CONFIG_DIR`, `COPILOT_HOME`,
//!   `USERPROFILE`, `APPDATA`, `GH_CONFIG_DIR`, ...: see `Paths::cli_env`),
//!   and `TEMP` / `TMP` point into the test's folder;
//! - every run, the setup included, starts in the fake `~/.acm/run`;
//! - `gh` (Copilot starts it) is a stand-in first on `PATH` that records its
//!   calls and gives nothing back, and the folders of the real `gh` are left
//!   out of `PATH` (when the CLI itself is in such a folder, the test is
//!   skipped). Copilot's tests check that no `gh` answered it
//!   (`gh_stayed_away`: every line of its logs about `gh auth token` is a
//!   failure), and as a positive control start `gh` the way acm would, which
//!   must be the stand-in, without a token, with `GH_CONFIG_DIR` in the fake
//!   home. Copilot 1.0.114 started the stand-in itself; 1.0.118 starts none
//!   here;
//! - the whole test folder is hashed before and after each run, and what a
//!   CLI wrote must lie where its documented writes go: every run of a CLI
//!   (`Real::run`), every switch and every update through acm takes the
//!   list of those places and checks it itself, so no run can skip it;
//! - the test folder is deleted at the end, passed or failed.
//!
//! They are not offline: Claude Code connected to Anthropic's servers on
//! every command when measured (not with
//! `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, which acm now sets on every
//! `claude` it starts, `update::CLAUDE_ENV`; the marketplace test records
//! where it asks to connect through a proxy on this computer that lets
//! nothing through), and Copilot asks `gh` for a sign-in to github.com
//! (without one, it connected nowhere when measured; the connections of an
//! earlier measurement may have come from the real `gh` handing it the token
//! of the system's key store, inferred; its first start unpacks its package
//! into the fake
//! `%LOCALAPPDATA%/copilot/pkg`). What each run wrote, its exit code and
//! time are printed (`--nocapture`). A CLI that is not installed is
//! skipped. One test runs at a time.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use acm_core::cli::{self, ChildEnv, RunLimits, RunOutput};
use acm_core::market::catalogs::{self, row_id};
use acm_core::market::manage::copilot::{plugins_in_refusal, take_answer};
use acm_core::market::manage::{self, MarketPlanRequest};
use acm_core::model::{HarnessId, Kind};
use acm_core::paths::{GitPhase, Paths};
use acm_core::safefs::SafeFs;
use acm_core::scan;
use acm_core::update::{self, CheckCtx, GithubBase, OutcomeKind};
use acm_core::write::engine::{self, Hooks};
use acm_core::write::toggle::{self, Request};

/// Variable that chooses these tests.
const CHOOSE: &str = "ACM_TEST_REAL_CLI";

/// The real CLIs run one at a time (they share `TEMP` and the network).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// The test folder (fake home, marketplaces, temporary files, the `gh`
/// stand-in), deleted when the test ends (also when it fails): the CLIs may
/// leave sign-in or account data there.
struct FakeRoot(PathBuf);

impl Drop for FakeRoot {
    fn drop(&mut self) {
        // Something a CLI started may still hold a file for a moment.
        for _ in 0..40 {
            if !self.0.exists() || fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("the test folder could not be deleted: {}", self.0.display());
    }
}

/// A fake home for the real CLIs (see the module docs).
struct Real {
    root: FakeRoot,
    home: PathBuf,
    paths: Paths,
    /// What the `gh` stand-in recorded (one line per call).
    gh_log: PathBuf,
    /// `TEMP` and `TMP` as they were, put back at the end.
    saved: Vec<(&'static str, Option<OsString>)>,
    _one: MutexGuard<'static, ()>,
}

impl Drop for Real {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            // SAFETY: one test at a time (`ONE_AT_A_TIME`), and nothing else
            // in this test binary reads these variables.
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

/// The `gh` stand-in: records its arguments and whether a token reached
/// it, prints nothing and fails (as `gh` does without a sign-in).
const GH_STAND_IN: &str = r#"
use std::io::Write;
fn main() {
    let exe = std::env::current_exe().unwrap();
    let log = exe.with_file_name("gh-calls.log");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut seen = Vec::new();
    for n in ["GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "COPILOT_GITHUB_TOKEN"] {
        if std::env::var_os(n).is_some() { seen.push(n); }
    }
    let dir = std::env::var_os("GH_CONFIG_DIR").map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
    let _ = writeln!(f, "{}\ttokens={}\tGH_CONFIG_DIR={}", args.join(" "), seen.join(","), dir);
    std::process::exit(1);
}
"#;

/// Builds the `gh` stand-in into `dir` (`gh.exe`) with `rustc`.
fn build_gh(dir: &Path) -> bool {
    fs::create_dir_all(dir).unwrap();
    let src = dir.join("gh_stand_in.rs");
    fs::write(&src, GH_STAND_IN).unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out = std::process::Command::new(rustc)
        .args(["--edition", "2021", "-o"])
        .arg(dir.join("gh.exe"))
        .arg(&src)
        .output();
    match out {
        Ok(o) if o.status.success() => dir.join("gh.exe").is_file(),
        Ok(o) => {
            eprintln!("rustc: {}", String::from_utf8_lossy(&o.stderr));
            false
        }
        Err(e) => {
            eprintln!("rustc: {e}");
            false
        }
    }
}

/// A folder of `PATH` that holds a `gh`.
fn holds_gh(d: &Path) -> bool {
    ["gh.exe", "gh.cmd", "gh.bat", "gh.com", "gh.ps1", "gh"]
        .iter()
        .any(|n| d.join(n).is_file())
}

/// `None` (skipped) unless chosen, or when one of `needs` cannot be run
/// without the real `gh` on `PATH`.
fn real(needs: &[&str]) -> Option<Real> {
    if std::env::var(CHOOSE).as_deref() != Ok("1") {
        eprintln!("the real CLIs run only with {CHOOSE}=1: skipped");
        return None;
    }
    let one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap().keep();
    let root = FakeRoot(dir.clone());
    let home = dir.join("home");
    let tmp = dir.join("tmp");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&tmp).unwrap();
    let gh_dir = dir.join("gh-bin");
    if !build_gh(&gh_dir) {
        eprintln!("the gh stand-in could not be built: skipped");
        return None;
    }
    let original = std::env::var_os("PATH").unwrap_or_default();
    let kept: Vec<PathBuf> = std::env::split_paths(&original)
        .filter(|d| !holds_gh(d))
        .collect();
    let left_out = std::env::split_paths(&original).count() - kept.len();
    // A `codex` that is not on `PATH` (the one the Codex app ships), in a
    // debug test run only (stage M's decision M1).
    let codex_dir = std::env::var_os("ACM_TEST_CODEX_DIR")
        .map(PathBuf::from)
        .filter(|d| cfg!(debug_assertions) && needs.contains(&"codex") && !holds_gh(d));
    let path =
        std::env::join_paths(std::iter::once(gh_dir.clone()).chain(kept).chain(codex_dir)).unwrap();
    let paths = Paths::from_home(&home).with_cli_path(path);
    fs::create_dir_all(paths.run_dir()).unwrap();
    for name in needs {
        if cli::resolve_in(name, &paths.cli_search()).is_err() {
            eprintln!("{name} is not installed, or only in a folder that also holds gh: skipped");
            return None;
        }
    }
    let gh = cli::resolve_in("gh", &paths.cli_search()).unwrap();
    assert!(
        gh.program
            .to_string_lossy()
            .eq_ignore_ascii_case(&gh_dir.join("gh.exe").to_string_lossy()),
        "gh is the stand-in: {:?}",
        gh.program
    );
    eprintln!("PATH: {left_out} folder(s) holding gh left out; the stand-in comes first");
    let saved = vec![
        ("TEMP", std::env::var_os("TEMP")),
        ("TMP", std::env::var_os("TMP")),
    ];
    // SAFETY: see `Drop for Real`.
    unsafe {
        std::env::set_var("TEMP", &tmp);
        std::env::set_var("TMP", &tmp);
    }
    Some(Real {
        root,
        home,
        paths,
        gh_log: gh_dir.join("gh-calls.log"),
        saved,
        _one: one,
    })
}

// ---- what the CLIs wrote -----------------------------------------------------------

/// Every file and folder under `root`: its path from `root` (with `/`) and
/// its size and SHA-256 (`dir` for a folder, `link` for a link).
fn tree(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.file_type().is_symlink() {
                out.insert(rel, "link".into());
            } else if m.is_dir() {
                out.insert(rel, "dir".into());
                stack.push(p);
            } else if m.len() > 512 * 1024 {
                // Large files (Copilot's package): size and time only.
                out.insert(rel, format!("{} {:?}", m.len(), m.modified().ok()));
            } else {
                let mut h = Sha256::new();
                if let Ok(b) = fs::read(&p) {
                    h.update(&b);
                }
                let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
                out.insert(rel, format!("{} {}", m.len(), &hex[..16]));
            }
        }
    }
    out
}

/// What changed between two [`tree`]s: added, changed and removed paths.
#[derive(Debug, Default)]
struct Changes {
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
}

impl Changes {
    fn of(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Changes {
        let mut c = Changes::default();
        for (k, v) in after {
            match before.get(k) {
                None => c.added.push(k.clone()),
                Some(b) if b != v && v != "dir" => c.changed.push(k.clone()),
                _ => {}
            }
        }
        for k in before.keys() {
            if !after.contains_key(k) {
                c.removed.push(k.clone());
            }
        }
        c
    }

    fn all(&self) -> impl Iterator<Item = &String> {
        self.added.iter().chain(&self.changed).chain(&self.removed)
    }

    /// Only the top two levels of each path (a summary for the log).
    fn print(&self) {
        for (label, list) in [
            ("+", &self.added),
            ("~", &self.changed),
            ("-", &self.removed),
        ] {
            if list.is_empty() {
                continue;
            }
            let shown: Vec<&String> = list.iter().take(40).collect();
            eprintln!("   {label} {} path(s): {shown:?}", list.len());
        }
    }

    /// Every change lies under one of `allowed` (paths from the test
    /// folder, `home/...`), or is a folder made on the way to one.
    fn assert_within(&self, label: &str, allowed: &[&str]) {
        let outside: Vec<&String> = self
            .all()
            .filter(|p| {
                !allowed.iter().any(|a| {
                    *p == a.trim_end_matches('/')
                        || p.starts_with(a)
                        || a.starts_with(&format!("{p}/"))
                })
            })
            .collect();
        assert!(
            outside.is_empty(),
            "{label} wrote outside {allowed:?}: {outside:?}"
        );
    }
}

/// The places the CLIs write in a fake home (documented in
/// `docs/PLAN.md`, P4b and P5 stage 3), as paths from the test folder.
const CLAUDE_WRITES: &[&str] = &["home/.claude/", "home/.claude.json", "tmp/"];
const COPILOT_WRITES: &[&str] = &[
    "home/.copilot/",
    "home/AppData/Local/copilot/",
    "tmp/",
    "gh-bin/gh-calls.log",
];
/// What acm itself writes for a switch or an update (its backups).
const ACM_WRITES: &[&str] = &["home/.acm/backups/"];

/// The last line of `stdout` that is not empty, as JSON.
fn last_json(stdout: &str) -> Option<serde_json::Value> {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty())?;
    serde_json::from_str(line.trim()).ok()
}

fn short(s: &str) -> String {
    let s = s.trim();
    let mut out: String = s.chars().take(1500).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out.replace('\n', "\n      ")
}

impl Real {
    /// `~/.acm/run` (made with the fake home).
    fn run_dir(&self) -> PathBuf {
        self.paths.run_dir()
    }

    /// `Paths::cli_env` with `extra` on top, in `~/.acm/run`.
    fn env(&self, extra: &[(&str, &str)]) -> ChildEnv {
        let mut e = self.paths.cli_env();
        for (k, v) in extra {
            e.vars.push((k.to_string(), OsString::from(v)));
        }
        e.cwd = Some(self.run_dir());
        e
    }

    /// Runs `program` with `args` (in `~/.acm/run`, the environment of
    /// [`Real::env`]), prints what it did (exit code, time, output and the
    /// paths it changed) and checks that every change lies under `allowed`
    /// (the places that CLI writes).
    fn run(
        &self,
        label: &str,
        program: &str,
        args: &[&str],
        extra: &[(&str, &str)],
        allowed: &[&str],
    ) -> (RunOutput, Duration) {
        let keys: Vec<&str> = extra.iter().map(|(k, _)| *k).collect();
        let label = if keys.is_empty() {
            label.to_string()
        } else {
            format!("{label} {keys:?}")
        };
        let (out, took, _) = self.run_with(&label, program, args, &self.env(extra), allowed);
        (out, took)
    }

    /// As [`Real::run`], with the whole environment given; also returns
    /// what changed.
    fn run_with(
        &self,
        label: &str,
        program: &str,
        args: &[&str],
        env: &ChildEnv,
        allowed: &[&str],
    ) -> (RunOutput, Duration, Changes) {
        let before = tree(&self.root.0);
        let started = Instant::now();
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let out = cli::run(
            program,
            &args,
            &self.paths.cli_search(),
            env,
            RunLimits {
                timeout: Duration::from_secs(300),
                keep_tail: true,
                ..RunLimits::default()
            },
        )
        .unwrap_or_else(|e| panic!("{label}: {e}"));
        let took = started.elapsed();
        let ch = Changes::of(&before, &tree(&self.root.0));
        eprintln!(
            "== {label}: {program} {args:?} -> exit {:?} in {:.1} s",
            out.code,
            took.as_secs_f64()
        );
        if !out.stdout.trim().is_empty() {
            eprintln!("   stdout: {}", short(&out.stdout));
        }
        if !out.stderr.trim().is_empty() {
            eprintln!("   stderr: {}", short(&out.stderr));
        }
        ch.print();
        ch.assert_within(label, allowed);
        (out, took, ch)
    }

    /// git with acm's environment for a fake home (no system or person's
    /// settings), in `dir`.
    fn git(&self, dir: &Path, args: &[&str]) {
        let mut env = self.paths.git_env(GitPhase::Write);
        env.cwd = Some(dir.to_path_buf());
        let mut all = vec![
            "-c".to_string(),
            "user.name=acm test".into(),
            "-c".into(),
            "user.email=test@example.invalid".into(),
            "-c".into(),
            "init.defaultBranch=main".into(),
            "-c".into(),
            "core.autocrlf=false".into(),
        ];
        all.extend(args.iter().map(|s| s.to_string()));
        let out = cli::run(
            "git",
            &all,
            &self.paths.cli_search(),
            &env,
            RunLimits::default(),
        )
        .unwrap();
        assert_eq!(out.code, Some(0), "git {args:?}: {out:?}");
    }

    /// The calls the `gh` stand-in recorded.
    fn gh_calls(&self) -> Vec<String> {
        fs::read_to_string(&self.gh_log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The `gh` stand-in was started (the positive control of leaving the
    /// real one out) and no token variable reached it (the stand-in writes
    /// the names of those that are set; calls at the same time may share a
    /// line of its log).
    fn gh_was_called_without_a_token(&self) {
        let calls = self.gh_calls();
        eprintln!("   gh calls: {}", calls.len());
        assert!(
            calls.iter().any(|c| c.contains("auth")),
            "Copilot never started the gh stand-in: {calls:?}"
        );
        assert!(
            !calls.iter().any(|c| c.contains("TOKEN")),
            "a token reached gh: {calls:?}"
        );
        let fake = self.paths.appdata().join("GitHub CLI");
        assert!(
            calls
                .iter()
                .filter(|c| c.contains("GH_CONFIG_DIR="))
                .all(|c| c.contains(&*fake.to_string_lossy())),
            "GH_CONFIG_DIR outside the fake home: {calls:?}"
        );
    }

    /// Nothing is left in `~/.acm/run`.
    fn run_dir_is_empty(&self, label: &str) {
        let left: Vec<String> = fs::read_dir(self.run_dir())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.is_empty(), "{label} left {left:?} in ~/.acm/run");
    }
}

/// No account of the person running the tests reached the fake home
/// (acm passes no account or session variables to the CLIs).
fn no_account_in(paths: &Paths) {
    let f = paths.claude_json();
    if let Ok(text) = fs::read_to_string(&f) {
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        for key in ["oauthAccount", "primaryApiKey"] {
            assert!(v.get(key).is_none(), "{key} in the fake ~/.claude.json");
        }
    }
}

/// A switch through acm's plan and engine, started in `~/.acm/run` (as the
/// plan sets it, like the updates); what it changed must lie under
/// `allowed` or acm's backups.
fn switch(r: &Real, name: &str, on: bool, allowed: &[&str]) {
    let paths = &r.paths;
    let s = scan::scan(paths);
    let a = s
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}: {:?}", s.harnesses));
    assert!(a.readers[0].switchable, "{:?}", a.readers[0].reason);
    let p = toggle::plan_toggle(
        paths,
        &s,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: None,
        },
    )
    .unwrap();
    for c in &p.commands {
        assert_eq!(c.cwd.as_deref(), Some(r.run_dir().as_path()), "{name}");
    }
    let hooks = Hooks {
        cli_timeout: Some(Duration::from_secs(180)),
        ..Hooks::default()
    };
    let before = tree(&r.root.0);
    let started = Instant::now();
    engine::apply(paths, &p, &hooks).unwrap_or_else(|e| panic!("{name} {on}: {e}"));
    let ch = Changes::of(&before, &tree(&r.root.0));
    eprintln!(
        "== acm switch {name} {on}: {:.1} s",
        started.elapsed().as_secs_f64()
    );
    ch.print();
    ch.assert_within(
        &format!("acm's switch of {name}"),
        &[allowed, ACM_WRITES].concat(),
    );
    let s = scan::scan(paths);
    let a = s
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap();
    assert_eq!(a.readers[0].enabled, Some(on), "{name}");
}

/// An update through acm's plan and engine, as the server runs it: the
/// plan (`update::plugins::plan`), `engine::apply` (precheck, the CLI in
/// `~/.acm/run`, verify) and the record of the result. What it changed
/// must lie under `allowed` or acm's backups.
fn update_with_acm(r: &Real, name: &str, allowed: &[&str]) -> engine::Applied {
    let paths = &r.paths;
    let s = scan::scan(paths);
    let mut s2 = s.clone();
    update::annotate(&mut s2, paths, &update::state::Store::load(paths));
    let a = s2
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}"));
    let info = a.update_info.clone().unwrap();
    assert!(info.can_apply, "{name}: {:?}", info.reason);
    let cancel = AtomicBool::new(false);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let p = update::plugins::plan(&ctx, &s2, a).unwrap_or_else(|e| panic!("{name}: {e}"));
    let view = serde_json::to_value(acm_core::write::display::view(paths, &p)).unwrap();
    eprintln!(
        "== acm plan of {name}: {}",
        serde_json::to_string_pretty(&view["update"]).unwrap()
    );
    let before = tree(&r.root.0);
    let started = Instant::now();
    let applied = engine::apply(paths, &p, &Hooks::default())
        .unwrap_or_else(|e| panic!("{name}: {e} ({:?})", e));
    let ch = Changes::of(&before, &tree(&r.root.0));
    eprintln!(
        "== acm update {name}: {:.1} s, outcome {:?}, notes {:?}",
        started.elapsed().as_secs_f64(),
        applied.outcome,
        applied
            .notes
            .iter()
            .map(|n| n.en().to_string())
            .collect::<Vec<_>>()
    );
    ch.print();
    ch.assert_within(
        &format!("acm's update of {name}"),
        &[allowed, ACM_WRITES].concat(),
    );
    update::state::record_applied(paths, &p, &applied);
    applied
}

// ---- Claude Code --------------------------------------------------------------------

/// A folder marketplace `localmkt` with the plugin `demo` at `version`.
fn claude_market(dir: &Path, version: &str) {
    write(
        &dir.join(".claude-plugin/marketplace.json"),
        r#"{"name":"localmkt","owner":{"name":"x"},"plugins":[{"name":"demo","source":"./plugins/demo","description":"demo"}]}"#,
    );
    write(
        &dir.join("plugins/demo/.claude-plugin/plugin.json"),
        &format!(r#"{{"name":"demo","version":"{version}","description":"demo"}}"#),
    );
    write(
        &dir.join("plugins/demo/commands/hello.md"),
        &format!("---\ndescription: hello {version}\n---\nSay hello.\n"),
    );
}

fn enabled_in(paths: &Paths, key: &str) -> Option<bool> {
    let v: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.claude_settings()).ok()?).ok()?;
    v["enabledPlugins"][key].as_bool()
}

/// Installs `demo@localmkt` from a folder marketplace with the CLI itself.
fn claude_installed(r: &Real) -> PathBuf {
    let mkt = r.root.0.join("mkt");
    claude_market(&mkt, "1.0.0");
    let shown = mkt.to_string_lossy().into_owned();
    let (out, _) = r.run(
        "setup: marketplace add",
        "claude",
        &["plugin", "marketplace", "add", &shown],
        &[("DISABLE_TELEMETRY", "1")],
        CLAUDE_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let (out, _) = r.run(
        "setup: install",
        "claude",
        &["plugin", "install", "demo@localmkt", "--scope", "user"],
        &[("DISABLE_TELEMETRY", "1")],
        CLAUDE_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    mkt
}

/// `claude plugin update` and `enable` / `disable` with and without
/// `DISABLE_TELEMETRY=1`, and with
/// `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`: each must still do its
/// work. Then acm's own update, and the answers the stand-in of
/// `cli_update.rs` copies (up to date, not found).
#[test]
fn real_claude_cli_updates_a_plugin_in_a_fake_home() {
    let Some(r) = real(&["claude"]) else {
        return;
    };
    let mkt = claude_installed(&r);
    let key = "demo@localmkt";
    let variants: [(&str, &[(&str, &str)]); 3] = [
        ("plain", &[]),
        ("no telemetry", &[("DISABLE_TELEMETRY", "1")]),
        (
            "no nonessential traffic",
            &[("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")],
        ),
    ];
    for (i, (label, extra)) in variants.iter().enumerate() {
        let version = format!("1.{}.0", i + 1);
        claude_market(&mkt, &version);
        let (out, _) = r.run(
            &format!("claude update ({label})"),
            "claude",
            &["plugin", "update", key, "--scope", "user", "--json"],
            extra,
            CLAUDE_WRITES,
        );
        let json = last_json(&out.stdout).unwrap_or_else(|| panic!("{label}: {out:?}"));
        assert_eq!(out.code, Some(0), "{label}: {out:?}");
        assert_eq!(json["outcome"], "ok", "{label}: {json}");
        assert_eq!(json["updateOutcome"], "updated", "{label}: {json}");
        let installed: serde_json::Value =
            serde_json::from_slice(&fs::read(r.paths.claude_installed_plugins()).unwrap()).unwrap();
        assert_eq!(installed["plugins"][key][0]["version"], version.as_str());
        for on in [false, true] {
            let verb = if on { "enable" } else { "disable" };
            let (out, _) = r.run(
                &format!("claude {verb} ({label})"),
                "claude",
                &["plugin", verb, key, "--scope", "user", "--json"],
                extra,
                CLAUDE_WRITES,
            );
            assert_eq!(out.code, Some(0), "{verb} ({label}): {out:?}");
            assert_eq!(enabled_in(&r.paths, key), Some(on), "{verb} ({label})");
        }
    }
    // The answers acm reads (the stand-in copies their shapes).
    let (out, _) = r.run(
        "update again (up to date)",
        "claude",
        &["plugin", "update", key, "--scope", "user", "--json"],
        &[("DISABLE_TELEMETRY", "1")],
        CLAUDE_WRITES,
    );
    let json = last_json(&out.stdout).unwrap_or_else(|| panic!("{out:?}"));
    eprintln!("   up to date: exit {:?}, {json}", out.code);
    let (out, _) = r.run(
        "update of a plugin that is not installed",
        "claude",
        &[
            "plugin",
            "update",
            "nope@localmkt",
            "--scope",
            "user",
            "--json",
        ],
        &[("DISABLE_TELEMETRY", "1")],
        CLAUDE_WRITES,
    );
    eprintln!(
        "   not installed: exit {:?}, {:?}",
        out.code,
        last_json(&out.stdout)
    );

    // acm's own update: plan, precheck, the CLI, verify, record.
    claude_market(&mkt, "1.4.0");
    let applied = update_with_acm(&r, "demo", CLAUDE_WRITES);
    let o = applied.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Updated);
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (Some("1.3.0"), Some("1.4.0"))
    );
    // Up to date now: acm's update says so, and changes nothing.
    let applied = update_with_acm(&r, "demo", CLAUDE_WRITES);
    assert_eq!(applied.outcome.unwrap().kind, OutcomeKind::UpToDate);
    r.run_dir_is_empty("claude");
    no_account_in(&r.paths);
}

/// The P4b switch through acm (with `DISABLE_TELEMETRY=1`, as every
/// `claude` acm starts).
#[test]
fn real_claude_cli_switches_a_plugin_in_a_fake_home() {
    let Some(r) = real(&["claude"]) else {
        return;
    };
    claude_installed(&r);
    for on in [false, true] {
        switch(&r, "demo", on, CLAUDE_WRITES);
    }
    r.run_dir_is_empty("claude");
    no_account_in(&r.paths);
}

/// The fake home is a git working tree (as a home kept in git is): the
/// update still goes to the user's scope, and nothing is written for a
/// project there.
#[test]
fn real_claude_cli_updates_in_a_home_that_is_a_git_working_tree() {
    let Some(r) = real(&["claude", "git"]) else {
        return;
    };
    write(&r.home.join(".gitignore"), "AppData/\n");
    r.git(&r.home, &["init", "-q"]);
    let mkt = claude_installed(&r);
    claude_market(&mkt, "1.1.0");
    let applied = update_with_acm(&r, "demo", CLAUDE_WRITES);
    assert_eq!(applied.outcome.unwrap().kind, OutcomeKind::Updated);
    let installed: serde_json::Value =
        serde_json::from_slice(&fs::read(r.paths.claude_installed_plugins()).unwrap()).unwrap();
    let entries = installed["plugins"]["demo@localmkt"].as_array().unwrap();
    assert!(entries.iter().all(|e| e["scope"] == "user"), "{entries:?}");
    assert!(!r.home.join(".claude/settings.local.json").exists());
    r.run_dir_is_empty("claude");
}

/// The plugin `gdemo` at `version`, as a repository of its own holds it.
fn claude_plugin_repo(dir: &Path, version: &str) {
    write(
        &dir.join(".claude-plugin/plugin.json"),
        &format!(r#"{{"name":"gdemo","version":"{version}","description":"demo"}}"#),
    );
    write(
        &dir.join("commands/hello.md"),
        &format!("---\ndescription: hello {version}\n---\nSay hello.\n"),
    );
}

/// The record of `key` in the user's scope, as the CLI wrote it.
fn claude_record(r: &Real, key: &str) -> serde_json::Value {
    let installed: serde_json::Value =
        serde_json::from_slice(&fs::read(r.paths.claude_installed_plugins()).unwrap()).unwrap();
    installed["plugins"][key]
        .as_array()
        .and_then(|a| a.iter().find(|e| e["scope"] == "user"))
        .cloned()
        .unwrap_or_default()
}

/// A plugin kept in a git repository of its own, which the directory
/// marketplace names by `{"source": "url", "url": "file:///..."}` (most
/// real plugins come from an object source; the stage-3 test plan). Claude
/// Code clones it and records a `gitCommitSha`: the update, its answer when
/// up to date, and acm's own update, with what the CLI wrote and answered
/// printed. Added after the stage-3 measurement and not run yet when it
/// was added (docs/PLAN.md says so).
#[test]
fn real_claude_cli_updates_a_plugin_from_a_git_url() {
    let Some(r) = real(&["claude", "git"]) else {
        return;
    };
    let repo = r.root.0.join("gdemo.git");
    claude_plugin_repo(&repo, "1.0.0");
    r.git(&repo, &["init", "-q"]);
    r.git(&repo, &["add", "-A"]);
    r.git(&repo, &["commit", "-q", "-m", "1.0.0"]);
    let mkt = r.root.0.join("urlmkt");
    write(
        &mkt.join(".claude-plugin/marketplace.json"),
        &serde_json::json!({
            "name": "urlmkt",
            "owner": {"name": "x"},
            "plugins": [{
                "name": "gdemo",
                "source": {"source": "url", "url": file_url(&repo)},
                "description": "demo"
            }]
        })
        .to_string(),
    );
    let env: &[(&str, &str)] = &update::CLAUDE_ENV;
    let shown = mkt.to_string_lossy().into_owned();
    let (out, _) = r.run(
        "setup: marketplace add (url plugin)",
        "claude",
        &["plugin", "marketplace", "add", &shown],
        env,
        CLAUDE_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let key = "gdemo@urlmkt";
    let (out, _) = r.run(
        "setup: install (url plugin)",
        "claude",
        &["plugin", "install", key, "--scope", "user"],
        env,
        CLAUDE_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!("   record after the install: {}", claude_record(&r, key));

    // A new commit with a new version: the CLI's own update.
    claude_plugin_repo(&repo, "1.1.0");
    r.git(&repo, &["commit", "-q", "-am", "1.1.0"]);
    let (out, _) = r.run(
        "claude update (url plugin)",
        "claude",
        &["plugin", "update", key, "--scope", "user", "--json"],
        env,
        CLAUDE_WRITES,
    );
    eprintln!(
        "   answer: exit {:?}, {:?}; record: {}",
        out.code,
        last_json(&out.stdout),
        claude_record(&r, key)
    );
    let (out, _) = r.run(
        "claude update again (url plugin, up to date)",
        "claude",
        &["plugin", "update", key, "--scope", "user", "--json"],
        env,
        CLAUDE_WRITES,
    );
    eprintln!(
        "   answer: exit {:?}, {:?}",
        out.code,
        last_json(&out.stdout)
    );

    // acm's own update: the copy names an object source, so acm does not
    // know the new version ("decided by the CLI") and checks the record
    // against the CLI's `newVersion`.
    claude_plugin_repo(&repo, "1.2.0");
    r.git(&repo, &["commit", "-q", "-am", "1.2.0"]);
    let applied = update_with_acm(&r, "gdemo", CLAUDE_WRITES);
    eprintln!("   record after acm's update: {}", claude_record(&r, key));
    let o = applied.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Updated, "{o:?}");
    let applied = update_with_acm(&r, "gdemo", CLAUDE_WRITES);
    eprintln!("   acm's update again: {:?}", applied.outcome);
    r.run_dir_is_empty("claude");
    no_account_in(&r.paths);
}

// ---- Copilot --------------------------------------------------------------------------

/// A marketplace `<name>` with the plugin `plugin` at `version`
/// (`.github/plugin/marketplace.json`, the plugin's `plugin.json`).
fn copilot_market(dir: &Path, name: &str, plugin: &str, version: &str) {
    write(
        &dir.join(".github/plugin/marketplace.json"),
        &format!(
            r#"{{"name":"{name}","owner":{{"name":"x"}},"plugins":[{{"name":"{plugin}","source":"./plugins/{plugin}","description":"probe","version":"{version}"}}]}}"#
        ),
    );
    write(
        &dir.join(format!("plugins/{plugin}/plugin.json")),
        &format!(r#"{{"name":"{plugin}","description":"probe","version":"{version}"}}"#),
    );
}

/// `file:///C:/...` for a folder.
fn file_url(p: &Path) -> String {
    format!("file:///{}", p.to_string_lossy().replace('\\', "/"))
}

/// What [`copilot_installed`] set up.
struct CopilotSetup {
    /// The git repository of the marketplace `gitmkt`.
    repo: PathBuf,
    /// The copy of `dplug@dirmkt` (a directory marketplace's plugin) under
    /// `installed-plugins`, as an older Copilot left such copies.
    copy: PathBuf,
}

impl CopilotSetup {
    /// Puts the copy back when the CLI cleared it.
    fn leave_copy(&self) {
        if !self.copy.join("plugin.json").is_file() {
            write(
                &self.copy.join("plugin.json"),
                r#"{"name":"dplug","description":"probe","version":"0.1.0"}"#,
            );
        }
    }

    /// Whether the copy is there (it is left before each step).
    fn copy_state(&self) -> &'static str {
        if self.copy.exists() {
            "is there"
        } else {
            "is gone"
        }
    }

    /// The marketplace's repository at `version` (a new commit).
    fn bump(&self, r: &Real, version: &str) {
        copilot_market(&self.repo, "gitmkt", "probe-plugin", version);
        r.git(&self.repo, &["commit", "-q", "-am", version]);
    }
}

/// Copilot with a marketplace in a git repository on this computer (acm
/// updates its plugins: `probe-plugin@gitmkt` at 0.1.0) and a directory
/// marketplace (acm does not: `dplug@dirmkt`, with a copy of it under
/// `installed-plugins`).
fn copilot_installed(r: &Real) -> CopilotSetup {
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    // The directory marketplace (`marketplace add <path>`).
    let dmkt = r.root.0.join("dirmkt");
    copilot_market(&dmkt, "dirmkt", "dplug", "0.1.0");
    let shown = dmkt.to_string_lossy().into_owned();
    let (out, _) = r.run(
        "setup: marketplace add (folder)",
        "copilot",
        &["plugin", "marketplace", "add", &shown],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    // The git marketplace: `marketplace add` takes `owner/repo`, an https
    // or ssh URL or a path (measured: a `file://` URL is read as a path), so
    // its record is written as Copilot writes a git one.
    let repo = r.root.0.join("gitmkt");
    copilot_market(&repo, "gitmkt", "probe-plugin", "0.1.0");
    r.git(&repo, &["init", "-q"]);
    r.git(&repo, &["add", "-A"]);
    r.git(&repo, &["commit", "-q", "-m", "0.1.0"]);
    let settings = r.paths.copilot_settings();
    let mut s: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    s["extraKnownMarketplaces"]["gitmkt"] =
        serde_json::json!({"source": {"source": "git", "url": file_url(&repo)}});
    write(&settings, &serde_json::to_string_pretty(&s).unwrap());
    let (out, _) = r.run(
        "setup: install (git)",
        "copilot",
        &["plugin", "install", "probe-plugin@gitmkt"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let (out, _) = r.run(
        "setup: install (folder)",
        "copilot",
        &["plugin", "install", "dplug@dirmkt"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let setup = CopilotSetup {
        repo,
        copy: r.paths.copilot_installed_plugins().join("dirmkt/dplug"),
    };
    eprintln!(
        "   after the install from the directory marketplace, a copy under installed-plugins {}",
        setup.copy_state()
    );
    setup.leave_copy();
    setup
}

/// Copilot: whether `plugin list --json` alone clears the copy of a
/// directory marketplace's plugin (measured), `plugin update` and its
/// answers, then acm's own update and a switch (P4b).
#[test]
fn real_copilot_cli_updates_a_plugin_in_a_fake_home() {
    let Some(r) = real(&["copilot", "git"]) else {
        return;
    };
    let (out, _) = r.run(
        "help of marketplace add",
        "copilot",
        &["plugin", "marketplace", "add", "--help"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let c = copilot_installed(&r);
    // (3) Does `plugin list --json` alone clear the copy?
    let (out, _) = r.run(
        "copilot list",
        "copilot",
        &["plugin", "list", "--json"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!(
        "   after list: the directory marketplace's copy {}",
        c.copy_state()
    );
    // (2) `plugin update` with a newer version in the repository.
    c.leave_copy();
    c.bump(&r, "0.2.0");
    let (out, _) = r.run(
        "copilot update",
        "copilot",
        &["plugin", "update", "probe-plugin@gitmkt"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!(
        "   after update: the directory marketplace's copy {}",
        c.copy_state()
    );
    let (out, _) = r.run(
        "copilot update again (up to date)",
        "copilot",
        &["plugin", "update", "probe-plugin@gitmkt"],
        &[],
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let (out, _) = r.run(
        "copilot update of a plugin that is not installed",
        "copilot",
        &["plugin", "update", "nope@gitmkt"],
        &[],
        COPILOT_WRITES,
    );
    eprintln!("   not installed: exit {:?}", out.code);

    // acm's own update: Updated, then "already at latest". Copilot may
    // replace the plugin's files at the same version (measured), which acm
    // now tells by comparing the folder: up to date when it held the same
    // files, else an update that kept the version.
    c.leave_copy();
    c.bump(&r, "0.3.0");
    let applied = update_with_acm(&r, "probe-plugin", COPILOT_WRITES);
    let o = applied.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Updated);
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (Some("0.2.0"), Some("0.3.0"))
    );
    let applied = update_with_acm(&r, "probe-plugin", COPILOT_WRITES);
    let o = applied.outcome.unwrap();
    eprintln!("   acm's update at the latest version: {o:?}");
    assert!(
        o.kind == OutcomeKind::UpToDate || (o.kind == OutcomeKind::Updated && o.from == o.to),
        "{o:?}"
    );
    // A switch (P4b) in the same fake home.
    for on in [false, true] {
        switch(&r, "probe-plugin", on, COPILOT_WRITES);
    }
    r.run_dir_is_empty("copilot");
    gh_stayed_away(&r);
}

/// The fake home is a git working tree: Copilot's update through acm still
/// writes only its own places (no trust prompt, nothing for a project).
#[test]
fn real_copilot_cli_updates_in_a_home_that_is_a_git_working_tree() {
    let Some(r) = real(&["copilot", "git"]) else {
        return;
    };
    write(&r.home.join(".gitignore"), "AppData/\n");
    r.git(&r.home, &["init", "-q"]);
    let c = copilot_installed(&r);
    c.bump(&r, "0.2.0");
    let applied = update_with_acm(&r, "probe-plugin", COPILOT_WRITES);
    assert_eq!(applied.outcome.unwrap().kind, OutcomeKind::Updated);
    r.run_dir_is_empty("copilot");
    gh_stayed_away(&r);
}

// ---- marketplaces (stage M) ------------------------------------------------------------

/// A marketplace command of Copilot as acm starts it
/// (`Paths::market_cli_env`, in `~/.acm/run`). Prints every path it changed
/// (the unpacked package left aside) and the gh calls so far.
fn copilot_market_command(r: &Real, label: &str, args: &[&str]) -> RunOutput {
    let mut env = r.paths.market_cli_env("copilot");
    env.cwd = Some(r.run_dir());
    let (out, _, ch) = r.run_with(label, "copilot", args, &env, COPILOT_WRITES);
    let shown = |list: &[String]| -> Vec<String> {
        list.iter()
            .filter(|p| !p.starts_with("home/AppData/Local/copilot/pkg/") && !p.starts_with("tmp/"))
            .cloned()
            .collect()
    };
    eprintln!(
        "   all changes but pkg and tmp: + {:?} ~ {:?} - {:?}",
        shown(&ch.added),
        shown(&ch.changed),
        shown(&ch.removed)
    );
    eprintln!("   gh calls so far: {}", r.gh_calls().len());
    out
}

/// What the person would lose: the names in Copilot's `settings.json`
/// (never `config.json`) and the folders under `installed-plugins`.
fn copilot_state(r: &Real, label: &str) -> String {
    let settings: serde_json::Value = fs::read_to_string(r.paths.copilot_settings())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let names = |key: &str| -> Vec<String> {
        settings
            .get(key)
            .and_then(|v| v.as_object())
            .map(|m| m.iter().map(|(k, v)| format!("{k}={v}")).collect())
            .unwrap_or_default()
    };
    let installed: Vec<String> = tree(&r.paths.copilot_installed_plugins())
        .into_iter()
        .filter(|(_, v)| v != "dir")
        .map(|(k, v)| format!("{k} [{v}]"))
        .collect();
    let markets: Vec<String> = settings
        .get("extraKnownMarketplaces")
        .and_then(|v| v.as_object())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let state = format!(
        "marketplaces {markets:?}; enabledPlugins {:?}; installed-plugins {installed:?}",
        names("enabledPlugins")
    );
    eprintln!("   {label}: {state}");
    state
}

/// The three commands of the measurement (P0-1): the list, adding another
/// folder and removing another name; the state of the installed plugins
/// after each.
fn three_market_commands(r: &Real, label: &str) {
    let other = r.root.0.join("othermkt");
    copilot_market(&other, "othermkt", "oplug", "0.1.0");
    let shown = other.to_string_lossy().into_owned();
    let before = copilot_state(r, &format!("{label}: before"));
    for (step, args) in [
        (
            "list --json",
            vec!["plugin", "marketplace", "list", "--json"],
        ),
        (
            "add another folder",
            vec!["plugin", "marketplace", "add", &shown],
        ),
        (
            "remove another name",
            vec!["plugin", "marketplace", "remove", "othermkt"],
        ),
    ] {
        let out = copilot_market_command(r, &format!("{label}: {step}"), &args);
        assert_eq!(out.code, Some(0), "{out:?}");
        let after = copilot_state(r, &format!("{label}: after {step}"));
        let strip = |s: &str| {
            s.replace("\"othermkt\", ", "")
                .replace(", \"othermkt\"", "")
        };
        eprintln!(
            "   {label}: after {step}, plugins and their entries {}",
            if strip(&after) == strip(&before) {
                "unchanged"
            } else {
                "CHANGED"
            }
        );
    }
}

/// No `gh` answered Copilot, and the stand-in is the `gh` of the market
/// environment. Copilot 1.0.114 started the stand-in; 1.0.118 starts no `gh`
/// here (its log says "Failed to run `gh auth token`" with an empty program
/// path), so every line of its logs about that command must be such a
/// failure, and the positive control starts `gh` the way acm would.
fn gh_stayed_away(r: &Real) {
    let mut failed = 0;
    let logs = r.paths.copilot_dir().join("logs");
    for e in fs::read_dir(logs)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
    {
        for line in fs::read_to_string(e.path()).unwrap_or_default().lines() {
            if line.contains("gh auth token") {
                // The line is not printed: it comes from the CLI's own log.
                assert!(line.contains("Failed to run"), "a gh answered Copilot");
                failed += 1;
            }
        }
    }
    eprintln!(
        "   gh: {failed} failed attempt(s) in Copilot's logs, {} call(s) of the stand-in",
        r.gh_calls().len()
    );
    let mut env = r.paths.market_cli_env("copilot");
    env.cwd = Some(r.run_dir());
    let (out, _, _) = r.run_with(
        "positive control of the gh stand-in",
        "gh",
        &["auth", "token"],
        &env,
        COPILOT_WRITES,
    );
    assert_eq!(out.code, Some(1), "{out:?}");
    r.gh_was_called_without_a_token();
}

/// P0-1 (a): a plugin installed by the real CLI from a directory
/// marketplace (Copilot keeps its own record). The install copies nothing
/// (measured in stage 3), so a copy is left under `installed-plugins`.
#[test]
fn real_copilot_marketplace_commands_with_a_directory_plugin() {
    let Some(r) = real(&["copilot"]) else {
        return;
    };
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    let dmkt = r.root.0.join("dirmkt");
    copilot_market(&dmkt, "dirmkt", "dplug", "0.1.0");
    let shown = dmkt.to_string_lossy().into_owned();
    for args in [
        vec!["plugin", "marketplace", "add", shown.as_str()],
        vec!["plugin", "install", "dplug@dirmkt"],
    ] {
        let out = copilot_market_command(&r, "setup", &args);
        assert_eq!(out.code, Some(0), "{out:?}");
    }
    let copy = r.paths.copilot_installed_plugins().join("dirmkt/dplug");
    eprintln!(
        "   the install made a copy under installed-plugins: {}",
        copy.exists()
    );
    if !copy.exists() {
        write(
            &copy.join("plugin.json"),
            r#"{"name":"dplug","description":"probe","version":"0.1.0"}"#,
        );
    }
    three_market_commands(&r, "directory");
    let out = copilot_market_command(&r, "directory: plugin list", &["plugin", "list", "--json"]);
    assert_eq!(out.code, Some(0), "{out:?}");
    copilot_state(&r, "directory: after plugin list");
    let (out, _) = r.run("version", "copilot", &["--version"], &[], COPILOT_WRITES);
    assert_eq!(out.code, Some(0), "{out:?}");
    gh_stayed_away(&r);
    r.run_dir_is_empty("copilot marketplace (directory)");
}

/// P0-1 (a) with a git marketplace: a bare repository on this computer, a
/// plugin installed from it (its copy and record made by the CLI). Then the
/// same marketplace turned into a directory one in `settings.json`, so a
/// copy with a record belongs to a directory marketplace.
#[test]
fn real_copilot_marketplace_commands_with_a_git_plugin() {
    let Some(r) = real(&["copilot", "git"]) else {
        return;
    };
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    let work = r.root.0.join("gitmkt");
    copilot_market(&work, "gitmkt", "probe-plugin", "0.1.0");
    r.git(&work, &["init", "-q"]);
    r.git(&work, &["add", "-A"]);
    r.git(&work, &["commit", "-q", "-m", "0.1.0"]);
    let bare = r.root.0.join("gitmkt.git");
    r.git(
        &r.root.0,
        &["clone", "-q", "--bare", "gitmkt", "gitmkt.git"],
    );
    // `marketplace add` reads a `file://` URL as a path, so the record is
    // written as Copilot writes a git one.
    let settings = r.paths.copilot_settings();
    let record = |source: serde_json::Value| {
        let mut s: serde_json::Value = fs::read_to_string(&settings)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        s["extraKnownMarketplaces"]["gitmkt"] = serde_json::json!({ "source": source });
        write(&settings, &serde_json::to_string_pretty(&s).unwrap());
    };
    record(serde_json::json!({"source": "git", "url": file_url(&bare)}));
    let out = copilot_market_command(&r, "setup", &["plugin", "install", "probe-plugin@gitmkt"]);
    assert_eq!(out.code, Some(0), "{out:?}");
    three_market_commands(&r, "git");
    // The record now says a directory (as a copy from before Copilot read
    // directory marketplaces in place would look).
    record(serde_json::json!({"source": "directory", "path": work.to_string_lossy()}));
    three_market_commands(&r, "git turned directory");
    let out = copilot_market_command(&r, "list at the end", &["plugin", "list", "--json"]);
    assert_eq!(out.code, Some(0), "{out:?}");
    copilot_state(&r, "git turned directory: after plugin list");
    gh_stayed_away(&r);
    r.run_dir_is_empty("copilot marketplace (git)");
}

/// P1-2 item 4: the fake home is a git working tree and Claude's user
/// settings declare a marketplace. From `~/.acm/run`, as acm starts it,
/// Copilot's list must not name it (it would read `~/.claude/settings.json`
/// as the project's).
#[test]
fn real_copilot_marketplace_list_in_a_git_home_skips_claudes_declaration() {
    let Some(r) = real(&["copilot", "git"]) else {
        return;
    };
    let name = "acm-declared-by-claude";
    let declared = r.root.0.join("declaredmkt");
    copilot_market(&declared, name, "cplug", "0.1.0");
    write(
        &r.paths.claude_dir().join("settings.json"),
        &serde_json::json!({"extraKnownMarketplaces": {name: {"source": {
            "source": "directory",
            "path": declared.to_string_lossy(),
        }}}})
        .to_string(),
    );
    // A control: the same in the work tree's own Copilot settings.
    let repo_name = "acm-declared-by-repo";
    let by_repo = r.root.0.join("repomkt");
    copilot_market(&by_repo, repo_name, "rplug", "0.1.0");
    write(
        &r.home.join(".github/copilot/settings.json"),
        &serde_json::json!({"extraKnownMarketplaces": {repo_name: {"source": {
            "source": "directory",
            "path": by_repo.to_string_lossy(),
        }}}})
        .to_string(),
    );
    write(&r.home.join(".gitignore"), "AppData/\n");
    r.git(&r.home, &["init", "-q"]);
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    let dmkt = r.root.0.join("dirmkt");
    copilot_market(&dmkt, "dirmkt", "dplug", "0.1.0");
    let shown = dmkt.to_string_lossy().into_owned();
    for args in [
        vec!["plugin", "marketplace", "add", shown.as_str()],
        vec!["plugin", "install", "dplug@dirmkt"],
    ] {
        let out = copilot_market_command(&r, "setup", &args);
        assert_eq!(out.code, Some(0), "{out:?}");
    }
    // Positive control: without the ceiling, from the home itself and from
    // `~/.acm/run`.
    for (label, cwd) in [
        ("in the home", r.home.clone()),
        ("in ~/.acm/run", r.run_dir()),
    ] {
        let mut env = r.paths.cli_env();
        env.cwd = Some(cwd);
        let (out, _, _) = r.run_with(
            &format!("no ceiling, {label}"),
            "copilot",
            &["plugin", "marketplace", "list", "--json"],
            &env,
            COPILOT_WRITES,
        );
        assert_eq!(out.code, Some(0), "{out:?}");
        eprintln!(
            "   no ceiling, {label}: names Claude's declaration: {}, the repository's: {}",
            out.stdout.contains(name),
            out.stdout.contains(repo_name)
        );
    }
    let out = copilot_market_command(
        &r,
        "as acm starts it",
        &["plugin", "marketplace", "list", "--json"],
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!(
        "   as acm starts it: names Claude's declaration: {}, the repository's: {}",
        out.stdout.contains(name),
        out.stdout.contains(repo_name)
    );
    assert!(
        !out.stdout.contains(name),
        "P1-2 item 4: Copilot read ~/.claude/settings.json as the project's"
    );
    gh_stayed_away(&r);
    r.run_dir_is_empty("copilot marketplace (git home)");
}

// ---- marketplaces through acm (stage M, unit MK) --------------------------------------

/// Where Codex writes in a fake home.
const CODEX_WRITES: &[&str] = &["home/.codex/", "tmp/", "gh-bin/gh-calls.log"];

/// A request planned and applied as the server does it: the plan (files
/// only), then `engine::apply` (precheck, the CLI in `~/.acm/run` with the
/// marketplaces' environment, verify). What it changed must lie under
/// `allowed` or acm's backups, and is printed (the unpacked package of
/// Copilot left aside).
fn market_with_acm(
    r: &Real,
    label: &str,
    req: &MarketPlanRequest,
    allowed: &[&str],
) -> engine::Applied {
    let paths = &r.paths;
    let before = tree(&r.root.0);
    let p = manage::plan(paths, &scan::scan(paths), req, None)
        .unwrap_or_else(|e| panic!("{label}: {e}"));
    assert_eq!(before, tree(&r.root.0), "{label}: planning wrote");
    let commands: Vec<String> = p.commands.iter().map(|c| c.args.join(" ")).collect();
    eprintln!("== acm plan {label}: {commands:?}");
    let started = Instant::now();
    let applied = engine::apply(paths, &p, &Hooks::default())
        .unwrap_or_else(|e| panic!("{label}: {e} ({e:?})"));
    let ch = Changes::of(&before, &tree(&r.root.0));
    eprintln!(
        "== acm {label}: {:.1} s, outcome {:?}, notes {:?}",
        started.elapsed().as_secs_f64(),
        applied.outcome.as_ref().map(|o| (o.kind, o.name.clone())),
        applied
            .notes
            .iter()
            .map(|n| n.en().to_string())
            .collect::<Vec<_>>()
    );
    print_changes(&ch);
    ch.assert_within(&format!("acm's {label}"), &[allowed, ACM_WRITES].concat());
    applied
}

/// The paths a run changed, but Copilot's unpacked package, `TEMP` and
/// acm's backups.
fn print_changes(ch: &Changes) {
    let shown = |list: &[String]| -> Vec<String> {
        list.iter()
            .filter(|p| {
                !p.starts_with("home/AppData/Local/copilot/pkg")
                    && !p.starts_with("tmp/")
                    && !p.starts_with("home/.acm/backups")
            })
            .take(40)
            .cloned()
            .collect()
    };
    eprintln!(
        "   changed: + {:?} ~ {:?} - {:?}",
        shown(&ch.added),
        shown(&ch.changed),
        shown(&ch.removed)
    );
}

fn has_row(r: &Real, harness: HarnessId, name: &str) -> bool {
    catalogs::read(&r.paths, &SafeFs::new(&r.paths), harness)
        .into_rows()
        .iter()
        .any(|row| row.name == name)
}

fn add_request(harness: HarnessId, source: &Path) -> MarketPlanRequest {
    MarketPlanRequest::Add {
        harness,
        source: source.to_string_lossy().into_owned(),
        git_ref: None,
    }
}

fn remove_request(harness: HarnessId, name: &str) -> MarketPlanRequest {
    MarketPlanRequest::Remove {
        harness,
        marketplace_id: row_id(harness, name),
    }
}

/// The JSON of a settings file of the fake home (`{}` when absent).
fn json_file(p: &Path) -> serde_json::Value {
    fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

/// The keys of an object (names only).
fn keys(v: &serde_json::Value) -> Vec<String> {
    v.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// A proxy on this computer that records where each connection asks to go
/// and lets nothing through. What does not use the proxy variables (ssh,
/// say) is not seen.
struct Sink {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Sink {
    fn start() -> Sink {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let log = log.clone();
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let text = String::from_utf8_lossy(&buf[..n]);
                    // The method and the host only, never the headers.
                    let mut words = text.split_whitespace();
                    let method = words.next().unwrap_or("?").to_string();
                    let target = words.next().unwrap_or("?");
                    let host = target
                        .split_once("://")
                        .map_or(target, |(_, rest)| rest)
                        .split('/')
                        .next()
                        .unwrap_or("?");
                    log.lock().unwrap().push(format!("{method} {host}"));
                    let _ = s.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                });
            }
        });
        Sink { url, seen }
    }

    /// `env` with the proxy variables pointing here.
    fn on(&self, mut env: ChildEnv) -> ChildEnv {
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"] {
            env.vars.push((k.to_string(), OsString::from(&self.url)));
        }
        env
    }

    /// The connections asked for since the last call.
    fn take(&self) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(500));
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

/// Claude Code: the answers of `marketplace add|list|remove` as acm gives
/// them (and where they ask to connect with acm's variables), then acm's own
/// addition and removal of a folder marketplace, and a removal after a
/// plugin was installed from it (its records and `enabledPlugins` go).
#[test]
fn real_claude_cli_adds_and_removes_a_marketplace_in_a_fake_home() {
    let Some(r) = real(&["claude"]) else {
        return;
    };
    let claude = HarnessId::Claude;
    let mkt = r.root.0.join("mkt");
    claude_market(&mkt, "1.0.0");
    let shown = mkt.to_string_lossy().into_owned();
    let proxy = Sink::start();
    let run = |label: &str, args: &[&str]| -> RunOutput {
        let mut env = proxy.on(r.paths.market_cli_env("claude"));
        env.cwd = Some(r.run_dir());
        let (out, _, _) = r.run_with(label, "claude", args, &env, CLAUDE_WRITES);
        eprintln!("   {label}: asked to connect: {:?}", proxy.take());
        out
    };
    let add = [
        "plugin",
        "marketplace",
        "add",
        "--scope",
        "user",
        "--json",
        "--",
        shown.as_str(),
    ];
    let remove = [
        "plugin",
        "marketplace",
        "remove",
        "--json",
        "--",
        "localmkt",
    ];
    let out = run("marketplace add", &add);
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!("   add answered: {:?}", last_json(&out.stdout));
    eprintln!(
        "   known_marketplaces.json records: {}",
        json_file(&r.paths.claude_known_marketplaces())["localmkt"]["source"]
    );
    let out = run(
        "marketplace list --json",
        &["plugin", "marketplace", "list", "--json"],
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let listed: serde_json::Value = serde_json::from_str(out.stdout.trim()).unwrap_or_default();
    eprintln!(
        "   list --json: keys of each entry {:?}",
        listed
            .as_array()
            .map(|a| a.iter().map(keys).collect::<Vec<_>>())
    );
    // Known without a declaration, then added again.
    let settings = r.paths.claude_settings();
    let mut s = json_file(&settings);
    if let Some(o) = s
        .get_mut("extraKnownMarketplaces")
        .and_then(|v| v.as_object_mut())
    {
        o.remove("localmkt");
    }
    write(&settings, &serde_json::to_string_pretty(&s).unwrap());
    let out = run("add again, known without a declaration", &add);
    eprintln!(
        "   add again: exit {:?}, {:?}; declared again: {}",
        out.code,
        last_json(&out.stdout),
        json_file(&settings)["extraKnownMarketplaces"]
            .get("localmkt")
            .is_some()
    );
    let out = run("marketplace remove", &remove);
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!("   remove answered: {:?}", last_json(&out.stdout));
    assert!(
        json_file(&r.paths.claude_known_marketplaces())
            .get("localmkt")
            .is_none()
    );
    // The positive control of the proxy: without acm's variables for
    // `claude`.
    let mut env = proxy.on(r.paths.cli_env());
    env.cwd = Some(r.run_dir());
    r.run_with(
        "control: marketplace list without claude's variables",
        "claude",
        &["plugin", "marketplace", "list"],
        &env,
        CLAUDE_WRITES,
    );
    eprintln!("   control: asked to connect: {:?}", proxy.take());

    // acm's own addition and removal.
    let done = market_with_acm(
        &r,
        "add (folder)",
        &add_request(claude, &mkt),
        CLAUDE_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    assert!(has_row(&r, claude, "localmkt"));
    let done = market_with_acm(
        &r,
        "remove",
        &remove_request(claude, "localmkt"),
        CLAUDE_WRITES,
    );
    let o = done.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert!(o.readd.is_some());
    assert!(!has_row(&r, claude, "localmkt"));

    // With a plugin installed from it.
    market_with_acm(
        &r,
        "add (folder, again)",
        &add_request(claude, &mkt),
        CLAUDE_WRITES,
    );
    let key = "demo@localmkt";
    let (out, _) = r.run(
        "setup: install",
        "claude",
        &["plugin", "install", key, "--scope", "user"],
        &update::CLAUDE_ENV,
        CLAUDE_WRITES,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    assert_eq!(enabled_in(&r.paths, key), Some(true));
    let p = manage::plan(
        &r.paths,
        &scan::scan(&r.paths),
        &remove_request(claude, "localmkt"),
        None,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let plugins = &p.market.as_ref().unwrap().plugins;
    assert!(
        plugins.iter().any(|d| d.key == key && d.installed),
        "{plugins:?}"
    );
    let done = market_with_acm(
        &r,
        "remove with a plugin",
        &remove_request(claude, "localmkt"),
        CLAUDE_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    let installed = json_file(&r.paths.claude_installed_plugins());
    assert!(installed["plugins"].get(key).is_none(), "{installed}");
    assert_eq!(enabled_in(&r.paths, key), None);
    r.run_dir_is_empty("claude marketplace");
    no_account_in(&r.paths);
}

/// The top of the work tree git finds from `~/.acm/run` with `env` (none
/// when it finds none).
fn work_tree_from_run_dir(r: &Real, mut env: ChildEnv) -> Option<String> {
    env.cwd = Some(r.run_dir());
    let out = cli::run(
        "git",
        &["rev-parse".to_string(), "--show-toplevel".to_string()],
        &r.paths.cli_search(),
        &env,
        RunLimits::default(),
    )
    .unwrap();
    (out.code == Some(0)).then(|| out.stdout.trim().to_string())
}

/// The fake home is a git working tree: acm's addition and removal still go
/// to the user's scope, and git started from `~/.acm/run` with the
/// marketplaces' environment finds no work tree (`GIT_CEILING_DIRECTORIES`).
#[test]
fn real_claude_cli_manages_a_marketplace_in_a_home_that_is_a_git_working_tree() {
    let Some(r) = real(&["claude", "git"]) else {
        return;
    };
    write(&r.home.join(".gitignore"), "AppData/\n");
    r.git(&r.home, &["init", "-q"]);
    let with = r.paths.market_cli_env("claude");
    let mut without = with.clone();
    without.vars.retain(|(k, _)| k != "GIT_CEILING_DIRECTORIES");
    let (found, control) = (
        work_tree_from_run_dir(&r, with),
        work_tree_from_run_dir(&r, without),
    );
    eprintln!("   git from ~/.acm/run: with the ceiling {found:?}, without {control:?}");
    assert!(control.is_some(), "the control found no work tree");
    assert_eq!(found, None);

    let claude = HarnessId::Claude;
    let mkt = r.root.0.join("mkt");
    claude_market(&mkt, "1.0.0");
    let done = market_with_acm(
        &r,
        "add in a git home",
        &add_request(claude, &mkt),
        CLAUDE_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    let done = market_with_acm(
        &r,
        "remove in a git home",
        &remove_request(claude, "localmkt"),
        CLAUDE_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    assert!(!r.home.join(".claude/settings.local.json").exists());
    r.run_dir_is_empty("claude marketplace (git home)");
}

/// Copilot: what acm's addition of a folder adds to `settings.json` (key
/// names only), its list by a plan, then, with a plugin installed from it,
/// the refusal without `--force` and acm's removal with it.
#[test]
fn real_copilot_cli_adds_and_removes_a_marketplace_in_a_fake_home() {
    let Some(r) = real(&["copilot"]) else {
        return;
    };
    let copilot = HarnessId::Copilot;
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    let settings = r.paths.copilot_settings();
    write(&settings, "{\n  \"theme\": \"dark\"\n}\n");
    let dmkt = r.root.0.join("dirmkt");
    copilot_market(&dmkt, "dirmkt", "dplug", "0.1.0");
    let before = keys(&json_file(&settings));
    let done = market_with_acm(
        &r,
        "add (folder)",
        &add_request(copilot, &dmkt),
        COPILOT_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    let after = json_file(&settings);
    eprintln!(
        "   settings.json keys before {before:?}, after {:?}; extraKnownMarketplaces {:?}, entry keys {:?}",
        keys(&after),
        keys(&after["extraKnownMarketplaces"]),
        keys(&after["extraKnownMarketplaces"]["dirmkt"])
    );
    assert_eq!(after["theme"], "dark");

    let done = market_with_acm(
        &r,
        "list",
        &MarketPlanRequest::List { harness: copilot },
        COPILOT_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Listed);
    let list = take_answer(&r.paths)
        .expect("an answer")
        .result
        .unwrap_or_else(|why| panic!("{}", why.en()));
    eprintln!(
        "   list: {:?}",
        list.iter()
            .map(|l| (&l.name, l.is_default))
            .collect::<Vec<_>>()
    );
    assert!(list.iter().any(|l| l.name == "dirmkt"));

    let out = copilot_market_command(&r, "setup: install", &["plugin", "install", "dplug@dirmkt"]);
    assert_eq!(out.code, Some(0), "{out:?}");
    eprintln!(
        "   the install made a copy under installed-plugins: {}",
        r.paths
            .copilot_installed_plugins()
            .join("dirmkt/dplug")
            .exists()
    );
    let out = copilot_market_command(
        &r,
        "remove without --force",
        &["plugin", "marketplace", "remove", "dirmkt"],
    );
    let printed = format!("{}\n{}", out.stderr, out.stdout);
    let refused = plugins_in_refusal(&printed);
    eprintln!("   refused for {refused:?} (exit {:?})", out.code);
    assert_ne!(out.code, Some(0), "{out:?}");
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(has_row(&r, copilot, "dirmkt"));

    let p = manage::plan(
        &r.paths,
        &scan::scan(&r.paths),
        &remove_request(copilot, "dirmkt"),
        None,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(p.market.as_ref().unwrap().force);
    let done = market_with_acm(
        &r,
        "remove with --force",
        &remove_request(copilot, "dirmkt"),
        COPILOT_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    let after = json_file(&settings);
    assert!(!has_row(&r, copilot, "dirmkt"), "{:?}", keys(&after));
    assert!(after["enabledPlugins"].get("dplug@dirmkt").is_none());
    gh_stayed_away(&r);
    r.run_dir_is_empty("copilot marketplace (add and remove)");
}

/// The fake home is a git working tree: acm's addition and removal of a
/// folder marketplace by Copilot write only its own places.
#[test]
fn real_copilot_cli_manages_a_marketplace_in_a_home_that_is_a_git_working_tree() {
    let Some(r) = real(&["copilot", "git"]) else {
        return;
    };
    write(&r.home.join(".gitignore"), "AppData/\n");
    r.git(&r.home, &["init", "-q"]);
    let copilot = HarnessId::Copilot;
    fs::create_dir_all(r.paths.copilot_dir()).unwrap();
    let dmkt = r.root.0.join("dirmkt");
    copilot_market(&dmkt, "dirmkt", "dplug", "0.1.0");
    let done = market_with_acm(
        &r,
        "add in a git home",
        &add_request(copilot, &dmkt),
        COPILOT_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    let done = market_with_acm(
        &r,
        "remove in a git home",
        &remove_request(copilot, "dirmkt"),
        COPILOT_WRITES,
    );
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    assert!(!r.home.join(".github").exists());
    gh_stayed_away(&r);
    r.run_dir_is_empty("copilot marketplace (git home)");
}

/// Codex (when there is one, see the module docs): acm's addition and
/// removal of a folder marketplace, what they do to a `config.toml` with a
/// BOM and CRLF, and the answer to a second addition.
#[test]
fn real_codex_cli_adds_and_removes_a_marketplace_in_a_fake_home() {
    let Some(r) = real(&["codex"]) else {
        return;
    };
    let codex = HarnessId::Codex;
    let config = r.paths.codex_config();
    write(&config, "\u{feff}# mine\r\nmodel = \"x\"\r\n");
    let mkt = r.root.0.join("cxmkt");
    write(
        &mkt.join(".agents/plugins/marketplace.json"),
        r#"{"name":"cxmkt","plugins":[]}"#,
    );
    let done = market_with_acm(&r, "add (folder)", &add_request(codex, &mkt), CODEX_WRITES);
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    let text = fs::read(&config).unwrap();
    eprintln!(
        "   config.toml after the addition: BOM {}, CR {}, comment kept {}",
        text.starts_with(&[0xEF, 0xBB, 0xBF]),
        text.contains(&b'\r'),
        String::from_utf8_lossy(&text).contains("# mine")
    );
    let shown = mkt.to_string_lossy().into_owned();
    let mut env = r.paths.market_cli_env("codex");
    env.cwd = Some(r.run_dir());
    let (out, _, _) = r.run_with(
        "add again",
        "codex",
        &["plugin", "marketplace", "add", &shown, "--json"],
        &env,
        CODEX_WRITES,
    );
    eprintln!("   add again: exit {:?}", out.code);
    let done = market_with_acm(&r, "remove", &remove_request(codex, "cxmkt"), CODEX_WRITES);
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    assert!(!has_row(&r, codex, "cxmkt"));
    r.run_dir_is_empty("codex marketplace");
}
