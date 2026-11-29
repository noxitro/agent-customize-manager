//! The updates of skills whose real folder is in a git working tree (P5,
//! `update::git`), with the real git: the check (P5a) and the plan, the
//! fast-forward, its checks and its undo (P5c). Skipped when git is not on
//! `PATH`.
//!
//! Nothing here reaches the real profile: every repository is in a fake
//! home under cargo's folder for test files; acm's git runs with the fake
//! home's emptied environment ([`Paths::git_env`]), and the git that builds
//! the repositories with an emptied one as well (a temporary `HOME`, no
//! system settings, a temporary global settings file, and a ceiling that
//! keeps it from looking for a repository above the test's folder). Remotes
//! are bare repositories in the fake home, or a server on `127.0.0.1`. No
//! test asks the network beyond this PC.
//!
//! One test runs acm's git for a "real" home (acm's environment inherited)
//! and so changes this process's environment first (a temporary profile,
//! and variables a calling session could have set); it holds [`ENV`] for
//! writing, every other test holds it for reading.

mod cli_stub;

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock, RwLock, RwLockReadGuard};
use std::time::{Duration, SystemTime};

use acm_core::cli::{self, KEPT_VARS};
use acm_core::market::net::HttpFetcher;
use acm_core::model::{Asset, CliState, GitFacts, Kind, UpdateCode, UpdateMethod, UpdateState};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::Describe;
use acm_core::update::git::{self, GitLimits};
use acm_core::update::state::{GitRecord, Relation, Store};
use acm_core::update::{
    self as update, CheckCtx, CheckPart, GithubBase, OutcomeKind, PlanRequest, UndoScope,
    UpdateError,
};
use acm_core::write::display;
use acm_core::write::engine::{self, Applied, Expect, Hooks, Plan, PlanKind, WriteError};

static ENV: RwLock<()> = RwLock::new(());

fn shared() -> RwLockReadGuard<'static, ()> {
    ENV.read().unwrap_or_else(|e| e.into_inner())
}

/// What acm logs (every test of this binary).
struct Capture(Mutex<Vec<String>>);

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, r: &log::Record<'_>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(r.args().to_string());
    }
    fn flush(&self) {}
}

static LOGGED: Capture = Capture(Mutex::new(Vec::new()));

/// The log so far (logging starts with the first call).
fn logged() -> Vec<String> {
    static ON: OnceLock<()> = OnceLock::new();
    ON.get_or_init(|| {
        let _ = log::set_logger(&LOGGED);
        log::set_max_level(log::LevelFilter::Trace);
    });
    LOGGED.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

const LIMITS: GitLimits = GitLimits {
    local: Duration::from_secs(30),
    remote: Duration::from_secs(30),
    fetch: Duration::from_secs(60),
    output: 1024 * 1024,
    command_line: git::MAX_COMMAND_LINE,
};

/// A fake home under cargo's folder for test files, and git.
struct Env {
    _tmp: tempfile::TempDir,
    /// The test's folder (the fake home is `root/home`).
    root: PathBuf,
    home: PathBuf,
    paths: Paths,
    git: PathBuf,
}

/// `None` (the test is skipped) when git is not on `PATH`.
fn env() -> Option<Env> {
    let Ok(spec) = cli::resolve_in("git", &cli::SearchEnv::from_process()) else {
        eprintln!("git が見つからないため飛ばします");
        return None;
    };
    let tmp = tempfile::Builder::new()
        .prefix("update_git-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    // As it is (not `\\?\`: git does not read settings files given so).
    let root = tmp.path().to_path_buf();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = acm test\n\temail = acm-test\n\
         [init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n",
    )
    .unwrap();
    let paths = Paths::from_home(&home);
    Some(Env {
        _tmp: tmp,
        root,
        home,
        paths,
        git: spec.program,
    })
}

impl Env {
    /// git in `dir` with an emptied environment (see the module docs).
    fn raw(&self, dir: &Path, args: &[&str]) -> Output {
        let mut c = Command::new(&self.git);
        c.arg("-C").arg(dir).args(args).env_clear();
        for k in KEPT_VARS {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        c.env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_CEILING_DIRECTORIES", &self.root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        c.output().unwrap()
    }

    /// [`Env::raw`] that must succeed; its output.
    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.raw(dir, args);
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn head(&self, dir: &Path) -> String {
        self.git(dir, &["rev-parse", "HEAD"])
    }

    /// A commit of `file` with `text` in `dir`.
    fn commit(&self, dir: &Path, file: &str, text: &str) {
        let p = dir.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", file]);
    }

    /// A bare remote `up`, the working tree `work` with two skills, pushed
    /// and tracking `origin/main`, and `other`, another clone of `up`.
    fn repos(&self) -> Repos {
        let up = self.home.join("remotes").join("up.git");
        let src = self.home.join("src");
        fs::create_dir_all(&up).unwrap();
        fs::create_dir_all(&src).unwrap();
        self.git(&up, &["init", "-q", "--bare", "-b", "main"]);
        let work = src.join("work");
        fs::create_dir_all(&work).unwrap();
        self.git(&work, &["init", "-q", "-b", "main"]);
        self.commit(&work, "skills/a/SKILL.md", &skill_md("a"));
        self.commit(&work, "skills/b/SKILL.md", &skill_md("b"));
        self.git(&work, &["remote", "add", "origin", up.to_str().unwrap()]);
        self.git(&work, &["push", "-q", "-u", "origin", "main"]);
        self.git(&src, &["clone", "-q", up.to_str().unwrap(), "other"]);
        Repos {
            up,
            work,
            other: src.join("other"),
        }
    }

    /// The skill `name` as the scan lists it, read through a junction
    /// `~/.claude/skills/<name>` to `target`, with the facts of the working
    /// tree `top` (what the scan finds from the files of `.git`).
    fn skill(&self, name: &str, target: &Path, top: &Path) -> Asset {
        let link = self.home.join(".claude").join("skills").join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        if !link.exists() {
            junction::create(target, &link).unwrap();
        }
        let resp = scan::scan(&self.paths);
        let mut a = resp
            .assets
            .into_iter()
            .find(|a| a.kind == Kind::Skill && a.name == name)
            .unwrap_or_else(|| panic!("skill {name}"));
        a.upd.git = Some(self.facts(top));
        a
    }

    fn facts(&self, top: &Path) -> GitFacts {
        let top = fs::canonicalize(top).unwrap();
        let branch = self.git(&top, &["branch", "--show-current"]);
        GitFacts {
            git_dir: top.join(".git"),
            head: Some(self.head(&top)),
            branch: (!branch.is_empty()).then_some(branch),
            toplevel: top,
        }
    }

    /// A check of `assets` with `paths`.
    fn check_with(&self, paths: &Paths, assets: &[Asset], limits: GitLimits) -> Store {
        let cancel = AtomicBool::new(false);
        let github = GithubBase::production();
        let ctx = CheckCtx {
            paths,
            github: &github,
            now: SystemTime::now(),
            cancel: &cancel,
        };
        let mut store = Store::default();
        let refs: Vec<&Asset> = assets.iter().collect();
        git::check_with(&ctx, &refs, &mut store, &mut CheckPart::default(), limits);
        store
    }

    fn check(&self, assets: &[Asset]) -> Store {
        self.check_with(&self.paths, assets, LIMITS)
    }

    /// The record of the working tree of `a`, checked alone.
    fn record(&self, a: &Asset) -> GitRecord {
        let store = self.check(std::slice::from_ref(a));
        let key = git::record_key(&a.upd.git.as_ref().unwrap().toplevel);
        store
            .git
            .get(&key)
            .cloned()
            .unwrap_or_else(|| panic!("no record: {store:?}"))
    }

    /// The facts of `a` read again (after the test changed the tree).
    fn again(&self, a: &mut Asset) {
        let top = a.upd.git.as_ref().unwrap().toplevel.clone();
        a.upd.git = Some(self.facts(&top));
    }
}

struct Repos {
    up: PathBuf,
    work: PathBuf,
    other: PathBuf,
}

fn skill_md(name: &str) -> String {
    format!("---\nname: {name}\ndescription: Skill {name}\n---\n\nBody of {name}.\n")
}

fn code(rec: &GitRecord) -> Option<UpdateCode> {
    rec.error.as_deref().map(|c| UpdateCode::parse(c).unwrap())
}

/// Every file under `dir` with its size and time of change.
fn listing(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

// ---- what a check finds --------------------------------------------------------------------

/// Up to date: one record for the two skills of the tree, and nothing
/// written in the working tree, its `.git` or the remote.
#[test]
fn a_check_writes_nothing_and_covers_the_whole_tree() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let b = e.skill("b", &r.work.join("skills/b"), &r.work);
    let before = (listing(&r.work), listing(&r.up));
    let store = e.check(&[a.clone(), b.clone()]);
    assert_eq!(before, (listing(&r.work), listing(&r.up)));
    assert_eq!(store.git.len(), 1, "{store:?}");
    let rec = store.git.values().next().unwrap();
    assert_eq!(rec.relation, Relation::Same, "{rec:?}");
    assert_eq!(rec.error, None);
    assert_eq!(rec.head, a.upd.git.as_ref().unwrap().head);
    assert_eq!(rec.remote_sha, rec.head);
    assert_eq!(rec.branch.as_deref(), Some("main"));
    assert_eq!(rec.remote.as_deref(), Some("origin"));
    // A remote on this PC has no host.
    assert_eq!(rec.host, None);
    let v = git::view(rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Latest);
    // The record holds no address of the remote.
    let json = serde_json::to_string(rec).unwrap();
    assert!(
        !json.contains("up.git") && !json.contains("remotes"),
        "{json}"
    );
}

/// Behind: without the remote's commits here the count is not known; once
/// they are fetched it is.
#[test]
fn behind_with_and_without_the_new_commits_here() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.commit(&r.other, "skills/a/more.md", "1");
    e.commit(&r.other, "skills/a/more.md", "2");
    e.git(&r.other, &["push", "-q"]);
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let rec = e.record(&a);
    assert_eq!(
        (rec.relation, rec.behind, code(&rec)),
        (Relation::Behind, None, None)
    );
    assert_eq!(rec.remote_sha.as_deref(), Some(e.head(&r.other).as_str()));
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert_eq!(v.latest, Some(git::short(&e.head(&r.other))));
    assert!(v.note.unwrap().en().contains("once they are fetched"));
    e.git(&r.work, &["fetch", "-q"]);
    let rec = e.record(&a);
    assert_eq!((rec.relation, rec.behind), (Relation::Behind, Some(2)));
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.note.unwrap().en(), "The remote has 2 new commits");
}

#[test]
fn ahead_and_diverged() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.commit(&r.work, "skills/a/local.md", "mine");
    let mut a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let rec = e.record(&a);
    assert_eq!((rec.relation, code(&rec)), (Relation::Ahead, None));
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Latest);
    // The remote moves on as well: without its commits here, it looks
    // behind (the plan finds out); with them, diverged.
    e.commit(&r.other, "skills/a/theirs.md", "theirs");
    e.git(&r.other, &["push", "-q"]);
    e.again(&mut a);
    assert_eq!(e.record(&a).relation, Relation::Behind);
    e.git(&r.work, &["fetch", "-q"]);
    let rec = e.record(&a);
    assert_eq!((rec.relation, rec.behind), (Relation::Diverged, None));
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert!(v.refusal.unwrap().en().contains("diverged"));
}

/// No branch, no upstream, an upstream on this PC, an upstream gone from
/// the remote.
#[test]
fn what_stops_a_check() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let mut a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let up = r.up.to_str().unwrap();

    e.git(&r.work, &["checkout", "-q", "--detach"]);
    e.again(&mut a);
    assert_eq!(a.upd.git.as_ref().unwrap().branch, None);
    let rec = e.record(&a);
    assert_eq!(code(&rec), Some(UpdateCode::GitDetached), "{rec:?}");
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Unchecked);
    assert!(v.problem.unwrap().en().contains("detached HEAD"));
    e.git(&r.work, &["checkout", "-q", "main"]);

    e.git(&r.work, &["branch", "-q", "--unset-upstream", "main"]);
    e.again(&mut a);
    assert_eq!(code(&e.record(&a)), Some(UpdateCode::GitNoUpstream));

    e.git(&r.work, &["branch", "-q", "base"]);
    e.git(&r.work, &["branch", "-q", "--set-upstream-to=base", "main"]);
    assert_eq!(code(&e.record(&a)), Some(UpdateCode::GitLocalUpstream));

    e.git(&r.work, &["push", "-q", "origin", "main:feature"]);
    e.git(
        &r.work,
        &["branch", "-q", "--set-upstream-to=origin/feature", "main"],
    );
    assert_eq!(e.record(&a).relation, Relation::Same);
    e.git(&r.up, &["branch", "-q", "-D", "feature"]);
    let rec = e.record(&a);
    assert_eq!(code(&rec), Some(UpdateCode::GitUpstreamGone), "{rec:?}");
    assert_eq!(rec.remote_sha, None);
    // The remote's address is not kept.
    assert!(!serde_json::to_string(&rec).unwrap().contains(up));
}

/// Uncommitted changes and another git running stop the update, not the
/// check: the result is kept with them.
#[test]
fn changes_and_a_lock_are_kept_with_the_result() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.commit(&r.other, "skills/a/more.md", "new");
    e.git(&r.other, &["push", "-q"]);
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    // An untracked file is no change.
    fs::write(r.work.join("skills/a/notes.txt"), "mine").unwrap();
    assert_eq!(code(&e.record(&a)), None);
    fs::write(r.work.join("skills/a/SKILL.md"), "changed").unwrap();
    let rec = e.record(&a);
    assert_eq!(
        (rec.relation, code(&rec)),
        (Relation::Behind, Some(UpdateCode::GitDirty))
    );
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert!(v.problem.is_none());
    assert!(v.refusal.unwrap().en().contains("uncommitted changes"));
    fs::write(r.work.join(".git/index.lock"), "").unwrap();
    let rec = e.record(&a);
    assert_eq!(
        (rec.relation, code(&rec)),
        (Relation::Behind, Some(UpdateCode::GitLocked))
    );
    fs::remove_file(r.work.join(".git/index.lock")).unwrap();
}

#[test]
fn a_shallow_clone_is_not_checked() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let url = format!("file:///{}", r.up.to_str().unwrap().replace('\\', "/"));
    e.git(
        &e.home.join("src"),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );
    let shallow = e.home.join("src/shallow");
    assert_eq!(
        e.git(&shallow, &["rev-parse", "--is-shallow-repository"]),
        "true"
    );
    let a = e.skill("a", &shallow.join("skills/a"), &shallow);
    let rec = e.record(&a);
    assert_eq!(code(&rec), Some(UpdateCode::GitShallow), "{rec:?}");
    assert!(
        git::view(&rec, a.upd.git.as_ref().unwrap())
            .unwrap()
            .problem
            .is_some()
    );
}

/// A folder inside the tree given as its toplevel: without a `.git` of its
/// own git is not started; with one that is no repository, git does not
/// look further up (it would find the tree above) and acm does not go on.
#[test]
fn git_looks_in_the_toplevel_only() {
    let _g = shared();
    logged();
    let Some(e) = env() else { return };
    let r = e.repos();
    let mut a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let inner = a.upd.git.as_ref().unwrap().toplevel.join("skills");
    let f = a.upd.git.as_mut().unwrap();
    f.git_dir = f.toplevel.join(".git");
    f.toplevel = inner.clone();
    assert!(e.check(std::slice::from_ref(&a)).git.is_empty());
    fs::create_dir_all(inner.join(".git")).unwrap();
    a.upd.git.as_mut().unwrap().git_dir = inner.join(".git");
    let rec = e.record(&a);
    assert_eq!(code(&rec), Some(UpdateCode::GitFailed), "{rec:?}");
    assert_eq!(rec.remote, None);
    // git found no repository at all (not the tree above, which acm would
    // have refused as another toplevel).
    let shown = inner.to_string_lossy().into_owned();
    let lines: Vec<String> = logged()
        .into_iter()
        .filter(|l| l.contains(&shown))
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("rev-parse") && l.contains("not a git repository")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("other-toplevel")),
        "{lines:?}"
    );
}

/// A tree with nothing to read `HEAD` from is not checked at all.
#[test]
fn no_fingerprint_no_check() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let mut a = e.skill("a", &r.work.join("skills/a"), &r.work);
    a.upd.git.as_mut().unwrap().head = None;
    assert!(e.check(std::slice::from_ref(&a)).git.is_empty());
}

/// Output cut at the limit gives no answer: what was cut could change it.
#[test]
fn cut_output_is_no_answer() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    // Room for `git version` only.
    let limits = GitLimits {
        output: 40,
        ..LIMITS
    };
    let store = e.check_with(&e.paths, std::slice::from_ref(&a), limits);
    let rec = store.git.values().next().unwrap();
    assert_eq!(code(rec), Some(UpdateCode::GitFailed), "{rec:?}");
    assert_eq!(rec.relation, Relation::Unknown);
    assert_eq!(rec.remote_sha, None);
}

/// Without git, every tree says so.
#[test]
fn without_git() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let empty = e.root.join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let paths = e.paths.clone().with_cli_path(&empty);
    let store = e.check_with(&paths, std::slice::from_ref(&a), LIMITS);
    let rec = store.git.values().next().unwrap();
    assert_eq!(code(rec), Some(UpdateCode::GitMissing));
    assert_eq!(rec.head, a.upd.git.as_ref().unwrap().head);
    let v = git::view(rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(v.problem.unwrap().en(), "git was not found");
}

/// A check stopped before it starts asks nothing.
#[test]
fn a_stopped_check_asks_nothing() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let cancel = AtomicBool::new(true);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths: &e.paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let mut store = Store::default();
    git::check_with(&ctx, &[&a], &mut store, &mut CheckPart::default(), LIMITS);
    assert!(store.git.is_empty());
}

// ---- programs and the network ----------------------------------------------------------------

/// A program that writes `marker` when it runs, as git starts it (through
/// its shell), and the path git is given for it.
fn marker_script(dir: &Path, name: &str, marker: &Path, then: &str) -> String {
    let script = dir.join(name);
    let m = marker.to_str().unwrap().replace('\\', "/");
    fs::write(&script, format!("#!/bin/sh\necho ran > '{m}'\n{then}\n")).unwrap();
    script.to_str().unwrap().replace('\\', "/")
}

/// The fsmonitor program and the remote's upload program the working
/// tree's settings name: plain git starts them, acm's check does not.
#[test]
fn programs_named_in_the_settings_do_not_run() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let fsmon = e.root.join("fsmonitor-ran");
    let upload = e.root.join("uploadpack-ran");
    let s1 = marker_script(&e.root, "fsmon.sh", &fsmon, "exit 1");
    let s2 = marker_script(&e.root, "upload.sh", &upload, "exec git-upload-pack \"$@\"");
    e.git(&r.work, &["config", "core.fsmonitor", &s1]);
    e.git(&r.work, &["config", "remote.origin.uploadpack", &s2]);
    // Plain git does start them.
    e.raw(&r.work, &["status"]);
    e.raw(&r.work, &["ls-remote", "origin"]);
    assert!(fsmon.exists(), "the fsmonitor setting is not in effect");
    assert!(upload.exists(), "the uploadpack setting is not in effect");
    fs::remove_file(&fsmon).unwrap();
    fs::remove_file(&upload).unwrap();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let rec = e.record(&a);
    assert_eq!(
        (rec.relation, code(&rec)),
        (Relation::Same, None),
        "{rec:?}"
    );
    assert!(!fsmon.exists(), "the fsmonitor program ran");
    assert!(!upload.exists(), "the upload program ran");
}

/// An HTTP server on `127.0.0.1` that answers every request with `reply`,
/// or (`None`) keeps every connection open without a word.
fn server(reply: Option<&'static str>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held: Vec<TcpStream> = Vec::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            match reply {
                Some(r) => {
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf);
                    let _ = s.write_all(r.as_bytes());
                }
                None => held.push(s),
            }
        }
    });
    port
}

const UNAUTHORIZED: &str = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"acm\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// A remote that wants credentials: git does not ask for them, the check
/// stops, and neither the user, the password nor the query of the address
/// is kept or logged.
#[test]
fn credentials_are_not_asked_for_and_not_kept() {
    let _g = shared();
    logged();
    let Some(e) = env() else { return };
    let r = e.repos();
    let port = server(Some(UNAUTHORIZED));
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    for url in [
        format!("http://127.0.0.1:{port}/x.git"),
        format!("http://someone:TOKEN-SECRET@127.0.0.1:{port}/x.git?k=QUERY-SECRET"),
    ] {
        e.git(&r.work, &["remote", "set-url", "origin", &url]);
        let rec = e.record(&a);
        assert_eq!(code(&rec), Some(UpdateCode::GitAuth), "{url}: {rec:?}");
        assert_eq!(rec.host.as_deref(), Some("127.0.0.1"));
        let json = serde_json::to_string(&rec).unwrap();
        assert!(
            !json.contains("SECRET") && !json.contains("someone"),
            "{json}"
        );
    }
    let log = logged();
    assert!(log.iter().any(|l| l.contains("git_auth")), "{log:?}");
    for l in &log {
        assert!(!l.contains("SECRET") && !l.contains("someone"), "{l}");
    }
}

#[test]
fn a_remote_that_cannot_be_reached() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    // A port nobody listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    e.git(
        &r.work,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("http://127.0.0.1:{port}/x.git"),
        ],
    );
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let rec = e.record(&a);
    assert_eq!(code(&rec), Some(UpdateCode::FetchFailed), "{rec:?}");
    let v = git::view(&rec, a.upd.git.as_ref().unwrap()).unwrap();
    assert_eq!(
        v.problem.unwrap().en(),
        "git could not connect to the remote"
    );
}

/// A remote that never answers is stopped at the time limit.
#[test]
fn a_silent_remote_is_stopped() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let port = server(None);
    e.git(
        &r.work,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("http://127.0.0.1:{port}/x.git"),
        ],
    );
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let limits = GitLimits {
        remote: Duration::from_secs(3),
        ..LIMITS
    };
    let started = std::time::Instant::now();
    let store = e.check_with(&e.paths, std::slice::from_ref(&a), limits);
    assert!(started.elapsed() < Duration::from_secs(25));
    let rec = store.git.values().next().unwrap();
    assert_eq!(code(rec), Some(UpdateCode::GitTimeout), "{rec:?}");
}

/// The settings that start programs or send git elsewhere are named (with
/// their scope), their values never; acm's own `-c` settings are not.
#[test]
fn settings_that_start_programs_are_named() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    assert_eq!(git::disclosed_config(&e.paths, &r.work), Ok(Vec::new()));
    for (k, v) in [
        ("core.sshCommand", "ssh -i VALUE-SECRET"),
        ("core.gitProxy", "proxy-VALUE-SECRET"),
        (
            "credential.https://someone:TOKEN-SECRET@host.example.helper",
            "store",
        ),
        ("filter.x.clean", "clean-VALUE-SECRET"),
        ("remote.origin.uploadpack", "upload-VALUE-SECRET"),
        ("url.https://TOKEN-SECRET@host.example/.insteadOf", "gh:"),
        ("include.path", "inc-VALUE-SECRET"),
        ("includeIf.gitdir:x/.path", "inc2-VALUE-SECRET"),
        ("user.name", "not named"),
    ] {
        e.git(&r.work, &["config", k, v]);
    }
    let got = git::disclosed_config(&e.paths, &r.work).unwrap();
    let names: Vec<&str> = got.iter().map(|c| c.name.as_str()).collect();
    assert!(got.iter().all(|c| c.scope == "local"), "{got:?}");
    for want in [
        "core.sshcommand",
        "core.gitproxy",
        "filter.x.clean",
        "remote.origin.uploadpack",
        "include.path",
        "includeif.gitdir:x/.path",
    ] {
        assert!(names.contains(&want), "{want}: {names:?}");
    }
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("credential.") && n.ends_with(".helper"))
    );
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("url.") && n.ends_with(".insteadof"))
    );
    assert!(
        !names
            .iter()
            .any(|n| n.contains("user.name") || n.contains("askpass"))
    );
    let all = format!("{got:?}");
    assert!(!all.contains("SECRET") && !all.contains("someone"), "{all}");
}

// ---- a real home ---------------------------------------------------------------------------------

/// Variables a calling session may have set, which acm's git must not get:
/// each would make the check fail if it did.
fn injected(root: &Path) -> Vec<(&'static str, String)> {
    vec![
        (
            "GIT_DIR",
            root.join("elsewhere")
                .join(".git")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            "GIT_WORK_TREE",
            root.join("elsewhere").to_string_lossy().into_owned(),
        ),
        ("GIT_CONFIG_COUNT", "1".into()),
        ("GIT_CONFIG_KEY_0", "remote.origin.url".into()),
        (
            "GIT_CONFIG_VALUE_0",
            "http://127.0.0.1:9/injected.git".into(),
        ),
        ("GIT_CONFIG_PARAMETERS", "'core.bare'='true'".into()),
        ("GIT_ALLOW_PROTOCOL", "ext".into()),
        ("MSYS_NO_PATHCONV", "1".into()),
        ("MSYS2_ARG_CONV_EXCL", "*".into()),
        ("GIT_TRACE", "1".into()),
    ]
}

/// For the real home, acm's git inherits acm's environment less what a
/// calling session may have added. The "real" profile here is a temporary
/// folder: `HOME`, `USERPROFILE`, `XDG_CONFIG_HOME` and the global settings
/// point into it, and no system settings are read.
#[test]
fn a_real_home_does_not_pass_on_what_a_session_added() {
    let _w = ENV.write().unwrap_or_else(|e| e.into_inner());
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let profile = e.home.clone();
    let mut set: Vec<(&'static str, String)> = vec![
        ("HOME", profile.to_string_lossy().into_owned()),
        ("USERPROFILE", profile.to_string_lossy().into_owned()),
        (
            "XDG_CONFIG_HOME",
            profile.join(".config").to_string_lossy().into_owned(),
        ),
        (
            "GIT_CONFIG_GLOBAL",
            profile.join(".gitconfig").to_string_lossy().into_owned(),
        ),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
    ];
    set.extend(injected(&e.root));
    let saved: Vec<(&str, Option<std::ffi::OsString>)> =
        set.iter().map(|(k, _)| (*k, std::env::var_os(k))).collect();
    // SAFETY: every other test of this binary holds `ENV` for reading, so
    // nothing else reads the environment while it changes.
    unsafe {
        for (k, v) in &set {
            std::env::set_var(k, v);
        }
    }
    let paths = Paths::resolve_with(None, || Some(profile.clone())).unwrap();
    assert!(!paths.isolated());
    let store = e.check_with(&paths, std::slice::from_ref(&a), LIMITS);
    // SAFETY: as above.
    unsafe {
        for (k, v) in &saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
    let rec = store.git.values().next().unwrap();
    assert_eq!((rec.relation, code(rec)), (Relation::Same, None), "{rec:?}");
}

// ---- the scan ----------------------------------------------------------------------------

/// A stand-in `git` on the test `PATH` that records each start in
/// `calls.log` next to it and answers `version` with the version written in
/// `version.txt` (2.53.0 without one); any other command fails.
const STUB_GIT: &str = r#"'use strict';
const fs = require('fs');
const path = require('path');
const args = process.argv.slice(2);
fs.appendFileSync(path.join(__dirname, 'calls.log'), JSON.stringify(args) + '\n');
if (args.includes('version')) {
  let v = '2.53.0';
  try { v = fs.readFileSync(path.join(__dirname, 'version.txt'), 'utf8').trim(); } catch (_) {}
  console.log('git version ' + v);
  process.exit(0);
}
process.stderr.write('fatal: stand-in\n');
process.exit(1);
"#;

/// The fake home's paths with the stand-in `git` as the only one acm finds,
/// and the file it records its starts in.
fn stub_git(e: &Env, version: Option<&str>) -> (Paths, PathBuf) {
    let dir = e.root.join("stub-bin");
    let path = cli_stub::install_script(&dir, "git", STUB_GIT);
    let pkg = dir.join("node_modules").join("stub");
    if let Some(v) = version {
        fs::write(pkg.join("version.txt"), v).unwrap();
    }
    (e.paths.clone().with_cli_path(path), pkg.join("calls.log"))
}

/// The scan (with the update info and the stored checks laid over it)
/// starts no git: the stand-in `git` that acm would start is never run,
/// and the working tree's fsmonitor program, which a `git status` there
/// would start, does not run either. A check does start the stand-in.
#[test]
fn the_scan_never_starts_git() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let fsmon = e.root.join("fsmonitor-ran");
    let s = marker_script(&e.root, "fsmon.sh", &fsmon, "exit 1");
    e.git(&r.work, &["config", "core.fsmonitor", &s]);
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let (paths, calls) = stub_git(&e, None);
    for _ in 0..2 {
        let resp = scan::scan(&paths);
        assert_eq!(resp.cli.git, CliState::Ready, "the stand-in is found");
        let found = resp
            .assets
            .iter()
            .find(|a| a.kind == Kind::Skill && a.name == "a")
            .unwrap();
        assert!(found.upd.git.is_some(), "the scan found the working tree");
        let info = found.update_info.as_ref().unwrap();
        assert_eq!(info.method, Some(UpdateMethod::Git));
        assert!(info.can_check && info.can_apply, "{info:?}");
    }
    assert!(!calls.exists(), "the scan started git");
    assert!(!fsmon.exists(), "the scan ran git status");
    // What acm would start is the stand-in: a check starts it.
    e.check_with(&paths, std::slice::from_ref(&a), LIMITS);
    let log = fs::read_to_string(&calls).unwrap();
    assert!(log.contains("\"version\""), "{log}");
}

// ---- plans and the fast-forward (P5c) ------------------------------------------------------

impl Env {
    /// The plan of the skill `name`, from a fresh scan with `paths`;
    /// `hook` runs once the remote told its commit, before git fetches.
    fn plan_in(
        &self,
        paths: &Paths,
        name: &str,
        limits: GitLimits,
        hook: &dyn Fn(),
    ) -> Result<Plan, UpdateError> {
        let resp = scan::scan(paths);
        let a = resp
            .assets
            .iter()
            .find(|a| a.kind == Kind::Skill && a.name == name)
            .unwrap_or_else(|| panic!("skill {name}"));
        let cancel = AtomicBool::new(false);
        let github = GithubBase::production();
        let ctx = CheckCtx {
            paths,
            github: &github,
            now: SystemTime::now(),
            cancel: &cancel,
        };
        git::plan_with(&ctx, &resp, a, limits, hook)
    }

    fn plan(&self, name: &str) -> Result<Plan, UpdateError> {
        self.plan_in(&self.paths, name, LIMITS, &|| {})
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, plan, &Hooks::default())
    }

    /// A commit of `file` with `text` in `other`, pushed; the new commit.
    fn upstream(&self, r: &Repos, file: &str, text: &str) -> String {
        self.commit(&r.other, file, text);
        self.git(&r.other, &["push", "-q"]);
        self.head(&r.other)
    }

    /// The plan's undo: `reset --keep` from `to` back to `from`.
    fn undo(&self, plan: &Plan) -> Plan {
        let Expect::GitFastForward {
            toplevel,
            branch,
            from,
            to,
        } = &plan.commands[0].expect
        else {
            panic!("not a fast-forward")
        };
        let cmd = git::command(
            &self.paths,
            Expect::GitResetKeep {
                toplevel: toplevel.clone(),
                branch: branch.clone(),
                from: to.clone(),
                to: from.clone(),
            },
            plan.asset_id.as_deref().unwrap(),
        )
        .unwrap();
        Plan::new(
            PlanKind::Restore,
            acm_core::text!("戻す", "Restore"),
            plan.asset_id.clone(),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .with_commands(vec![cmd])
    }
}

/// The code, the files named and the first line of a refused plan.
fn refusal(r: Result<Plan, UpdateError>) -> (UpdateCode, Vec<String>, String) {
    match r {
        Err(UpdateError::Refused { code, lines, paths }) => {
            (code, paths, lines[0].en().to_string())
        }
        Err(e) => panic!("{e:?}"),
        Ok(p) => panic!("a plan was made: {:?}", p.update),
    }
}

/// Every file of a `.git` but its objects.
fn without_objects(dot_git: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let objects = dot_git.join("objects");
    listing(dot_git)
        .into_iter()
        .filter(|(p, ..)| !p.starts_with(&objects))
        .collect()
}

fn manifest(applied: &Applied) -> serde_json::Value {
    serde_json::from_slice(&fs::read(applied.backup_dir.join("manifest.json")).unwrap()).unwrap()
}

fn texts_en(t: &[acm_core::text::Text]) -> String {
    t.iter().map(|t| t.en()).collect::<Vec<_>>().join(" | ")
}

/// The whole way: the plan fetches objects only and shows what comes; the
/// fast-forward moves `HEAD`, runs no hook and no fsmonitor program, and
/// copies no file; its backup says where it was; the list says it is up
/// to date; `reset --keep` takes it back. Plain git does run the hooks.
#[test]
fn a_fast_forward_and_its_undo() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    e.skill("b", &r.work.join("skills/b"), &r.work);
    let from = e.head(&r.work);
    let ran = e.root.join("hook-ran");
    let hooks = r.work.join(".git/hooks");
    for h in ["post-merge", "post-checkout", "reference-transaction"] {
        marker_script(&hooks, h, &ran, "exit 0");
    }
    let fsmon = e.root.join("fsmonitor-ran");
    let s = marker_script(&e.root, "fsmon.sh", &fsmon, "exit 1");
    e.git(&r.work, &["config", "core.fsmonitor", &s]);
    // The skill changes, gains a script, and a file outside every skill.
    e.commit(
        &r.other,
        "skills/a/SKILL.md",
        &format!("{}More.\n", skill_md("a")),
    );
    e.commit(&r.other, "skills/a/run.sh", "echo hi\n");
    e.git(&r.other, &["update-index", "--chmod=+x", "skills/a/run.sh"]);
    e.git(&r.other, &["commit", "-q", "-m", "exec"]);
    let to = e.upstream(&r, "README.md", "readme\n");
    let dot_git = r.work.join(".git");
    let before = without_objects(&dot_git);

    let plan = e.plan("a").unwrap();
    // Objects only: no ref, no FETCH_HEAD, no file of the tree.
    assert_eq!(before, without_objects(&dot_git));
    assert!(!dot_git.join("FETCH_HEAD").exists());
    let probe = format!("{to}^{{commit}}");
    assert!(e.raw(&r.work, &["cat-file", "-e", &probe]).status.success());
    assert_eq!(e.head(&r.work), from);
    assert!(!ran.exists() && !fsmon.exists());

    assert_eq!(plan.kind, PlanKind::Update);
    assert!(plan.changes.is_empty() && plan.kept.is_empty());
    assert_eq!(plan.title.en(), "Update the repository of “a” with git");
    let [c] = plan.commands.as_slice() else {
        panic!("{:?}", plan.commands)
    };
    assert_eq!((c.program.as_str(), c.harness), ("git", None));
    let tail: Vec<&str> = c.args[c.args.len() - 6..]
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(
        tail,
        [
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-edit",
            "--no-stat",
            to.as_str()
        ]
    );
    // Hooks only in acm's empty folder, named with its drive (W-2); the
    // branch's own merge options do not apply (W-7).
    let hooks = e.paths.git_no_hooks_dir();
    let hooks_off = format!("core.hooksPath={}", hooks.display());
    assert!(hooks.is_absolute() && hooks.is_dir());
    for pair in [
        ["-c", hooks_off.as_str()],
        ["-c", "core.fsmonitor=false"],
        ["-c", "merge.autoStash=false"],
        ["-c", "branch.main.mergeOptions="],
    ] {
        assert!(c.args.windows(2).any(|w| w == pair), "{pair:?}");
    }
    assert!(
        !c.args.iter().any(|a| a.contains("/dev/null")),
        "{:?}",
        c.args
    );
    assert!(!c.args.iter().any(|a| a == "-C"), "{:?}", c.args);
    assert_eq!(c.cwd_shown.as_deref(), Some("~/src/work"));
    let top = fs::canonicalize(&r.work).unwrap();
    assert_eq!(
        c.expect,
        Expect::GitFastForward {
            toplevel: top.clone(),
            branch: "main".into(),
            from: from.clone(),
            to: to.clone(),
        }
    );
    let u = plan.update.as_ref().unwrap();
    assert_eq!((u.method, u.undo), (UpdateMethod::Git, UndoScope::Git));
    assert_eq!(
        (u.from.clone(), u.to.clone()),
        (git::short(&from), git::short(&to))
    );
    let commits = u.commits.as_ref().unwrap();
    assert_eq!(commits.count, 4);
    let subjects: Vec<&str> = commits.list.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(
        subjects,
        ["README.md", "exec", "skills/a/run.sh", "skills/a/SKILL.md"]
    );
    let g = u.git.as_ref().unwrap();
    assert_eq!((g.added, g.modified, g.removed), (2, 1, 0));
    assert_eq!(g.executables, ["skills/a/run.sh"]);
    assert_eq!(
        g.hooks,
        ["post-checkout", "post-merge", "reference-transaction"]
    );
    assert_eq!(
        (g.branch.as_str(), g.remote.as_str(), g.host.clone()),
        ("main", "origin", None)
    );
    // b's files do not change: no other asset is reached; README is another file.
    assert!(u.affected_assets.is_empty(), "{:?}", u.affected_assets);
    assert_eq!(u.other_files, Some(1));
    // A remote on this PC: no network.
    assert!(u.network.is_empty());
    let cautions = texts_en(&u.cautions);
    for want in [
        "git rewrites the working tree that the links point into (~/src/work)",
        "git already fetched the new commits",
        "hooks (post-checkout, post-merge, reference-transaction); acm does not run them",
    ] {
        assert!(cautions.contains(want), "{want}: {cautions}");
    }

    // On the screen: the working tree's files as its folder, no full path.
    let v = serde_json::to_value(display::view(&e.paths, &plan)).unwrap();
    assert_eq!(v["kind"], "update");
    assert_eq!(v["update"]["git"]["toplevel"], "~/src/work");
    assert_eq!(v["update"]["folder"]["root"], "~/src/work");
    assert_eq!(v["update"]["folder"]["added"], 2);
    assert_eq!(v["update"]["folder"]["modified"], 1);
    let listed: Vec<(&str, &str)> = v["update"]["folder"]["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["path"].as_str().unwrap(), p["action"].as_str().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            ("README.md", "create"),
            ("skills/a/SKILL.md", "edit"),
            ("skills/a/run.sh", "create")
        ]
    );
    assert_eq!(v["commands"][0]["cwd"], "~/src/work");
    let shown_args: Vec<&str> = v["commands"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        shown_args.contains(&"core.hooksPath=~/.acm/no-hooks"),
        "{shown_args:?}"
    );
    assert!(v["files"].as_array().unwrap().is_empty());
    let json = v.to_string();
    assert!(!json.contains("update_git-"), "a full path: {json}");

    let applied = e.apply(&plan).unwrap();
    assert_eq!(e.head(&r.work), to);
    assert_eq!(e.git(&r.work, &["branch", "--show-current"]), "main");
    assert!(applied.notes.is_empty(), "{:?}", applied.notes);
    let o = applied.outcome.clone().unwrap();
    assert_eq!(
        (o.kind, o.from, o.to),
        (
            OutcomeKind::Updated,
            Some(git::short(&from)),
            Some(git::short(&to))
        )
    );
    assert!(
        fs::read_to_string(r.work.join("skills/a/SKILL.md"))
            .unwrap()
            .contains("More.")
    );
    assert!(!ran.exists(), "a hook ran");
    assert!(!fsmon.exists(), "the fsmonitor program ran");
    // The backup copies no file; its subject says where the update went.
    let names: Vec<String> = fs::read_dir(&applied.backup_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["manifest.json"]);
    let m = manifest(&applied);
    assert_eq!(
        (m["kind"].as_str(), m["status"].as_str()),
        (Some("toggle"), Some("applied"))
    );
    assert_eq!(m["entries"], serde_json::json!([]));
    let s = &m["subject"];
    assert_eq!(
        (s["type"].as_str(), s["method"].as_str()),
        (Some("update"), Some("git"))
    );
    assert_eq!(s["git"]["from"], from.as_str());
    assert_eq!(s["git"]["to"], to.as_str());
    assert_eq!(s["git"]["branch"], "main");
    assert_eq!(s["git"]["remote"], "origin");
    assert_eq!(s["git"]["host"], "");
    assert!(s["git"]["gitDir"].as_str().unwrap().ends_with(".git"));
    assert_eq!(s["assets"], serde_json::json!([a.id]));
    // The list says it is up to date without a new check.
    update::state::record_applied(&e.paths, &plan, &applied);
    let resp = scan::scan(&e.paths);
    let now = resp.assets.iter().find(|x| x.id == a.id).unwrap();
    assert_eq!(now.update, UpdateState::Latest);

    // The undo: `reset --keep` back to where it was.
    let back = e.undo(&plan);
    let args = &back.commands[0].args;
    let tail: Vec<&str> = args[args.len() - 3..].iter().map(String::as_str).collect();
    assert_eq!(tail, ["reset", "--keep", from.as_str()]);
    let undone = e.apply(&back).unwrap();
    assert_eq!(e.head(&r.work), from);
    // Where `HEAD` went: from the update's commit back to the one before.
    let o = undone.outcome.clone().unwrap();
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (
            Some(git::short(&to).as_str()),
            Some(git::short(&from).as_str())
        )
    );
    assert!(undone.notes.is_empty());
    assert!(!r.work.join("skills/a/run.sh").exists());
    assert!(!ran.exists(), "a hook ran");

    // Plain git runs the hooks acm keeps off.
    e.git(&r.work, &["merge", "-q", "--ff-only", &to]);
    assert!(ran.exists(), "the hooks are not in effect");
}

/// `reset --keep` stops before it would lose a change to a file the update
/// changed; nothing is repaired or undone.
#[test]
fn the_undo_keeps_a_later_change() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let to = e.upstream(&r, "skills/a/SKILL.md", &format!("{}New.\n", skill_md("a")));
    let plan = e.plan("a").unwrap();
    e.apply(&plan).unwrap();
    let mine = format!("{}New.\nMine.\n", skill_md("a"));
    fs::write(r.work.join("skills/a/SKILL.md"), &mine).unwrap();
    let err = e.apply(&e.undo(&plan)).unwrap_err();
    assert_eq!(err.code(), "cli_failed", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(
        msg.contains("git stopped without undoing the update") && msg.contains("Nothing changed"),
        "{msg}"
    );
    assert_eq!(e.head(&r.work), to);
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/SKILL.md")).unwrap(),
        mine
    );
}

/// What stops a plan, each with its code: nothing new, uncommitted changes
/// (named), a lock, a detached `HEAD`, no upstream, an upstream on this PC
/// or gone, histories that diverged, no git, an old git, credentials asked
/// for.
#[test]
fn what_stops_a_plan() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.skill("b", &r.work.join("skills/b"), &r.work);
    let (code, _, line) = refusal(e.plan("a"));
    assert_eq!(
        (code, line.as_str()),
        (UpdateCode::NotUpdatable, "It is already up to date")
    );
    e.upstream(&r, "skills/a/more.md", "new\n");

    fs::write(r.work.join("skills/b/SKILL.md"), "changed").unwrap();
    let (code, paths, line) = refusal(e.plan("a"));
    assert_eq!(code, UpdateCode::GitDirty);
    assert_eq!(paths, ["skills/b/SKILL.md"]);
    assert!(line.contains("uncommitted changes"), "{line}");
    e.git(&r.work, &["checkout", "-q", "--", "skills/b/SKILL.md"]);

    fs::write(r.work.join(".git/index.lock"), "").unwrap();
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitLocked);
    fs::remove_file(r.work.join(".git/index.lock")).unwrap();

    e.git(&r.work, &["checkout", "-q", "--detach"]);
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitDetached);
    e.git(&r.work, &["checkout", "-q", "main"]);

    e.git(&r.work, &["branch", "-q", "--unset-upstream", "main"]);
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitNoUpstream);
    e.git(&r.work, &["branch", "-q", "base"]);
    e.git(&r.work, &["branch", "-q", "--set-upstream-to=base", "main"]);
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitLocalUpstream);
    e.git(&r.work, &["push", "-q", "origin", "main:feature"]);
    e.git(
        &r.work,
        &["branch", "-q", "--set-upstream-to=origin/feature", "main"],
    );
    e.git(&r.up, &["branch", "-q", "-D", "feature"]);
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitUpstreamGone);
    e.git(
        &r.work,
        &["branch", "-q", "--set-upstream-to=origin/main", "main"],
    );

    e.commit(&r.work, "skills/a/local.md", "mine\n");
    let (code, _, line) = refusal(e.plan("a"));
    assert_eq!(code, UpdateCode::GitDiverged);
    assert!(line.contains("cannot fast-forward"), "{line}");
    e.git(&r.work, &["reset", "-q", "--hard", "HEAD~1"]);
    // The way is clear again.
    assert!(e.plan("a").is_ok());

    // No git, and a git older than 2.40 (asked for its version only).
    let empty = e.root.join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let none = e.paths.clone().with_cli_path(&empty);
    assert_eq!(
        refusal(e.plan_in(&none, "a", LIMITS, &|| {})).0,
        UpdateCode::GitMissing
    );
    let (old, calls) = stub_git(&e, Some("2.39.5"));
    let (code, _, line) = refusal(e.plan_in(&old, "a", LIMITS, &|| {}));
    assert_eq!(code, UpdateCode::GitTooOld);
    assert!(line.contains("2.40"), "{line}");
    let log = fs::read_to_string(calls).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");

    // A remote that wants credentials: not asked for, not shown.
    let port = server(Some(UNAUTHORIZED));
    let url = format!("http://someone:TOKEN-SECRET@127.0.0.1:{port}/x.git");
    e.git(&r.work, &["remote", "set-url", "origin", &url]);
    let err = e.plan("a").unwrap_err();
    assert_eq!(err.code(), "git_auth", "{err:?}");
    assert!(!format!("{err:?}").contains("SECRET"));
}

/// More that stops a plan: a tree whose refs are kept as a reftable (no
/// git is started), and a remote that cannot be reached.
#[test]
fn a_plan_needs_a_readable_tree_and_its_remote() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let reftable = r.work.join(".git/reftable");
    fs::create_dir_all(&reftable).unwrap();
    let (paths, calls) = stub_git(&e, None);
    let (code, _, line) = refusal(e.plan_in(&paths, "a", LIMITS, &|| {}));
    assert_eq!(code, UpdateCode::NotUpdatable);
    assert!(line.contains("reftable"), "{line}");
    assert!(!calls.exists(), "git was started");
    fs::remove_dir(&reftable).unwrap();
    // A port nobody listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = format!("http://127.0.0.1:{port}/x.git");
    e.git(&r.work, &["remote", "set-url", "origin", &url]);
    let (code, _, line) = refusal(e.plan("a"));
    assert_eq!(code, UpdateCode::FetchFailed);
    assert_eq!(line, "git could not connect to the remote");
}

#[test]
fn a_shallow_clone_is_not_updated() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let url = format!("file:///{}", r.up.to_str().unwrap().replace('\\', "/"));
    e.git(
        &e.home.join("src"),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );
    let shallow = e.home.join("src/shallow");
    e.skill("a", &shallow.join("skills/a"), &shallow);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let before = without_objects(&shallow.join(".git"));
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitShallow);
    assert_eq!(before, without_objects(&shallow.join(".git")));
}

/// What an update may not bring in: a symbolic link, a submodule, Git LFS
/// files, files under another filter (each named).
#[test]
fn what_an_update_may_not_bring() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let to_index = |mode: &str, sha: &str, path: &str| {
        let info = format!("{mode},{sha},{path}");
        e.git(&r.other, &["update-index", "--add", "--cacheinfo", &info]);
        e.git(&r.other, &["commit", "-q", "-m", path]);
        e.git(&r.other, &["push", "-q"]);
    };
    let remove = |path: &str| {
        e.git(&r.other, &["rm", "-q", "--cached", path]);
        e.git(&r.other, &["commit", "-q", "-m", "drop"]);
        e.git(&r.other, &["push", "-q"]);
    };
    // A link to somewhere else (mode 120000; its blob is the target).
    let target = e.root.join("target.txt");
    fs::write(&target, "../../../secret").unwrap();
    let blob = e.git(&r.other, &["hash-object", "-w", target.to_str().unwrap()]);
    to_index("120000", &blob, "skills/a/link");
    let (code, paths, line) = refusal(e.plan("a"));
    assert_eq!(
        (code, paths),
        (UpdateCode::GitSymlink, vec!["skills/a/link".to_string()])
    );
    assert!(line.contains("symbolic link"), "{line}");
    remove("skills/a/link");
    // A submodule (a gitlink, mode 160000).
    let commit = e.head(&r.other);
    to_index("160000", &commit, "vendor/sub");
    let (code, paths, _) = refusal(e.plan("a"));
    assert_eq!(
        (code, paths),
        (UpdateCode::GitGitlink, vec!["vendor/sub".to_string()])
    );
    remove("vendor/sub");
    // Git LFS files, then another filter, by the attributes at the new
    // commit.
    e.commit(&r.other, "data/x.bin", "bin\n");
    e.upstream(&r, ".gitattributes", "*.bin filter=lfs\n");
    let (code, paths, line) = refusal(e.plan("a"));
    assert_eq!(
        (code, paths),
        (UpdateCode::GitLfs, vec!["data/x.bin".to_string()])
    );
    assert!(line.contains("Git LFS"), "{line}");
    e.commit(&r.other, "data/y.dat", "dat\n");
    e.upstream(&r, ".gitattributes", "*.dat filter=other\n");
    let (code, paths, line) = refusal(e.plan("a"));
    assert_eq!(
        (code, paths),
        (UpdateCode::GitFilter, vec!["data/y.dat".to_string()])
    );
    assert!(line.contains("filter other than LFS"), "{line}");
    // Without them, the update is planned.
    e.upstream(&r, ".gitattributes", "*.md text\n");
    assert!(e.plan("a").is_ok());
}

/// The paths of `check-attr` go in as many runs as the command line needs
/// (the Git LFS file in a later run is still found); a line that cannot
/// hold one path refuses the plan; output cut at the limit is no plan.
#[test]
fn long_updates_are_read_in_parts_or_not_at_all() {
    let _g = shared();
    logged();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    for i in 0..400 {
        let p = r.other.join(format!("many/file-{i:03}.md"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, format!("{i}\n")).unwrap();
    }
    fs::create_dir_all(r.other.join("zz")).unwrap();
    fs::write(r.other.join("zz/last.bin"), "bin\n").unwrap();
    e.commit(&r.other, ".gitattributes", "zz/*.bin filter=lfs\n");
    e.git(&r.other, &["push", "-q"]);
    let limits = GitLimits {
        command_line: 4000,
        ..LIMITS
    };
    let (code, paths, _) = refusal(e.plan_in(&e.paths, "a", limits, &|| {}));
    assert_eq!(
        (code, paths),
        (UpdateCode::GitLfs, vec!["zz/last.bin".to_string()])
    );
    let runs: Vec<String> = logged()
        .into_iter()
        .filter(|l| l.starts_with("check-attr を") && l.contains("402 件"))
        .collect();
    let n: usize = runs
        .last()
        .and_then(|l| l.split_whitespace().nth(2))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{runs:?}"));
    assert!(n >= 3, "{runs:?}");
    // Not even one path fits.
    let tiny = GitLimits {
        command_line: 10,
        ..LIMITS
    };
    let (code, _, line) = refusal(e.plan_in(&e.paths, "a", tiny, &|| {}));
    assert_eq!(code, UpdateCode::TooLarge);
    assert!(line.contains("too long to pass to git"), "{line}");
    // The list of files is cut at the output limit.
    let cut = GitLimits {
        output: 4096,
        ..LIMITS
    };
    let (code, _, line) = refusal(e.plan_in(&e.paths, "a", cut, &|| {}));
    assert_eq!(code, UpdateCode::TooLarge);
    assert!(line.contains("printed more than acm reads"), "{line}");
}

/// A skill renamed or removed, files that become or stop being executable,
/// untracked files in the way and the settings that start programs are
/// named (never the settings' values).
#[test]
fn what_the_confirmation_names() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let b = e.skill("b", &r.work.join("skills/b"), &r.work);
    e.commit(&r.other, "tools/plain.txt", "plain\n");
    e.commit(&r.other, "tools/keep.sh", "echo keep\n");
    e.git(&r.other, &["update-index", "--chmod=+x", "tools/keep.sh"]);
    e.git(&r.other, &["commit", "-q", "-m", "exec"]);
    e.git(&r.other, &["push", "-q"]);
    e.git(&r.work, &["pull", "-q", "--ff-only"]);
    e.git(&r.other, &["update-index", "--chmod=-x", "tools/keep.sh"]);
    e.git(&r.other, &["update-index", "--chmod=+x", "tools/plain.txt"]);
    e.git(&r.other, &["rm", "-q", "skills/b/SKILL.md"]);
    e.commit(
        &r.other,
        "skills/a/SKILL.md",
        "---\nname: a-two\ndescription: Skill a\n---\n",
    );
    e.upstream(&r, "skills/a/notes.md", "theirs\n");
    e.git(
        &r.work,
        &["config", "credential.helper", "store --file VALUE-SECRET"],
    );
    // A file here, not tracked, where the update adds one.
    fs::write(r.work.join("skills/a/notes.md"), "mine\n").unwrap();

    let plan = e.plan("a").unwrap();
    let u = plan.update.as_ref().unwrap();
    let cautions = texts_en(&u.cautions);
    for want in [
        "The name in ~/src/work/skills/a/SKILL.md changes from “a” to “a-two”",
        "The update deletes ~/src/work/skills/b/SKILL.md",
        "Files that become executable: tools/plain.txt",
        "Files that stop being executable: tools/keep.sh",
        "credential.helper (local)",
        "git stops without overwriting them: skills/a/notes.md",
    ] {
        assert!(cautions.contains(want), "{want}: {cautions}");
    }
    assert!(!cautions.contains("SECRET"), "{cautions}");
    let g = u.git.as_ref().unwrap();
    assert_eq!(
        g.config,
        [git::ConfigName {
            scope: "local".into(),
            name: "credential.helper".into()
        }]
    );
    assert!(g.executables.contains(&"tools/plain.txt".to_string()));
    // Both skills change: the other one is named by its id.
    assert_eq!(u.affected_assets, std::slice::from_ref(&b.id));
    let json = serde_json::to_string(&display::view(&e.paths, &plan)).unwrap();
    assert!(!json.contains("SECRET"), "{json}");
}

/// Ignored and untracked files in the way: git stops before it changes
/// anything, and says why; the file stays as it was.
#[test]
fn files_in_the_way_are_not_overwritten() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let from = e.head(&r.work);
    e.upstream(&r, "skills/a/notes.log", "theirs\n");
    fs::write(r.work.join(".git/info/exclude"), "notes.log\n").unwrap();
    fs::write(r.work.join("skills/a/notes.log"), "mine\n").unwrap();
    let plan = e.plan("a").unwrap();
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "cli_failed", "{err:?}");
    let p = err.problem();
    let msg = p.message().en().to_string();
    assert!(
        msg.contains("would overwrite files that are not tracked"),
        "{msg}"
    );
    assert!(
        p.cli_output
            .as_deref()
            .is_some_and(|o| o.contains("notes.log")),
        "{p:?}"
    );
    assert_eq!(e.head(&r.work), from);
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/notes.log")).unwrap(),
        "mine\n"
    );
    // Out of the way, a new plan goes through.
    fs::remove_file(r.work.join("skills/a/notes.log")).unwrap();
    let plan = e.plan("a").unwrap();
    e.apply(&plan).unwrap();
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/notes.log")).unwrap(),
        "theirs\n"
    );
}

/// Right before the fast-forward: a change to a tracked file, a moved
/// `HEAD` or a lock stops it, and nothing runs (no backup either).
#[test]
fn changes_after_the_plan_stop_the_fast_forward() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let from = e.head(&r.work);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let backups = e.paths.backups_dir();
    let count = || fs::read_dir(&backups).map(|d| d.count()).unwrap_or(0);

    let plan = e.plan("a").unwrap();
    fs::write(r.work.join("skills/a/SKILL.md"), "changed").unwrap();
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "stale", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(msg.contains("~/src/work"), "{msg}");
    e.git(&r.work, &["checkout", "-q", "--", "skills/a/SKILL.md"]);

    fs::write(r.work.join(".git/index.lock"), "").unwrap();
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "git_locked", "{err:?}");
    fs::remove_file(r.work.join(".git/index.lock")).unwrap();

    e.commit(&r.work, "skills/a/local.md", "mine\n");
    assert_eq!(e.apply(&plan).unwrap_err().code(), "stale");
    e.git(&r.work, &["reset", "-q", "--hard", &from]);
    assert_eq!(count(), 0, "a backup was made");
    // As it was planned, it goes through.
    e.apply(&plan).unwrap();
}

/// The remote moving after the plan changes nothing of it: the planned
/// commit is what the fast-forward reaches.
#[test]
fn the_planned_commit_is_the_one_applied() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let planned = e.upstream(&r, "skills/a/one.md", "1\n");
    let plan = e.plan("a").unwrap();
    let later = e.upstream(&r, "skills/a/two.md", "2\n");
    e.apply(&plan).unwrap();
    assert_eq!(e.head(&r.work), planned);
    assert!(!r.work.join("skills/a/two.md").exists());
    let next = e.plan("a").unwrap();
    assert_eq!(next.update.unwrap().to, git::short(&later));
}

/// The remote moving while the plan fetches (the commit it told is gone
/// from it) is `remote_moved`, which a new plan gets through.
#[test]
fn a_remote_that_moves_while_planning() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let from = e.head(&r.work);
    e.upstream(&r, "skills/a/one.md", "1\n");
    let rewrite = || {
        e.git(&r.other, &["reset", "-q", "--hard", "HEAD~1"]);
        e.commit(&r.other, "skills/a/other.md", "x\n");
        e.git(&r.other, &["push", "-q", "--force"]);
    };
    let err = e.plan_in(&e.paths, "a", LIMITS, &rewrite).unwrap_err();
    assert_eq!(err.code(), "remote_moved", "{err:?}");
    assert!(UpdateCode::RemoteMoved.retryable());
    assert_eq!(e.head(&r.work), from);
    let plan = e.plan("a").unwrap();
    assert_eq!(plan.update.unwrap().to, git::short(&e.head(&r.other)));
}

/// A fast-forward stopped at its time limit: git and what it started are
/// ended with the job, `.git/index.lock` is left as git left it, and acm
/// repairs nothing; the error says so and where.
#[test]
fn a_fast_forward_stopped_at_its_time_limit() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let mut plan = e.plan("a").unwrap();
    // After the plan: a filter that never ends when git checks a file out.
    fs::write(r.work.join(".git/info/attributes"), "* filter=slow\n").unwrap();
    e.git(
        &r.work,
        &["config", "filter.slow.smudge", "while :; do :; done"],
    );
    plan.commands[0].timeout = Some(Duration::from_secs(3));
    let started = std::time::Instant::now();
    let err = e.apply(&plan).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(err.code(), "cli_timeout", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(
        msg.contains("~/src/work may be left partway") && msg.contains("repairs nothing"),
        "{msg}"
    );
    let lock = r.work.join(".git/index.lock");
    assert!(lock.exists(), "git's lock is gone");
    // Left as it is: the next attempt is refused while it is there.
    fs::remove_file(r.work.join(".git/info/attributes")).unwrap();
    assert_eq!(e.apply(&plan).unwrap_err().code(), "git_locked");
    fs::remove_file(lock).unwrap();
}

/// The way the server makes a plan: the scan says acm can update it, and
/// the plan is a git one, holding no files.
#[test]
fn a_plan_through_the_update_entry() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let resp = scan::scan(&e.paths);
    let a = resp
        .assets
        .iter()
        .find(|a| a.kind == Kind::Skill && a.name == "a")
        .unwrap();
    assert!(a.update_info.as_ref().unwrap().can_apply);
    let cancel = AtomicBool::new(false);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths: &e.paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let req = PlanRequest {
        asset_id: a.id.clone(),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let plan = rt
        .block_on(update::plan_update::<HttpFetcher>(
            &ctx,
            None,
            &resp,
            &req,
            &|| {},
        ))
        .unwrap();
    assert_eq!(plan.update.as_ref().unwrap().method, UpdateMethod::Git);
    assert_eq!((plan.changes.len(), plan.held_bytes()), (0, 0));
}

// ---- what the review found (P5 stage 2) ---------------------------------------------------

/// git looks for hooks in acm's own empty folder only (W-2): named with
/// its drive (not `/dev/null`, which Git for Windows reads on the current
/// drive). With anything in it, or a link in its place, acm starts no git
/// at all; plain git given the same setting would run what is there.
#[test]
fn hooks_are_looked_for_in_acms_empty_folder_only() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    let a = e.skill("a", &r.work.join("skills/a"), &r.work);
    let from = e.head(&r.work);
    let to = e.upstream(&r, "skills/a/more.md", "new\n");
    let plan = e.plan("a").unwrap();
    let hooks = e.paths.git_no_hooks_dir();
    assert!(hooks.is_absolute() && hooks.is_dir());
    assert!(fs::read_dir(&hooks).unwrap().next().is_none());
    // A hook put there after the plan.
    let ran = e.root.join("hook-ran");
    marker_script(&hooks, "post-merge", &ran, "exit 0");
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "git_failed", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(msg.contains("~/.acm/no-hooks"), "{msg}");
    assert_eq!(e.head(&r.work), from);
    assert!(!ran.exists(), "a hook ran");
    // Neither a check nor a plan starts git then.
    assert_eq!(code(&e.record(&a)), Some(UpdateCode::GitFailed));
    let (code_, _, line) = refusal(e.plan("a"));
    assert_eq!(code_, UpdateCode::GitFailed);
    assert!(line.contains("~/.acm/no-hooks"), "{line}");
    // It is where git looks: plain git with the same setting runs it.
    let hooks_off = format!("core.hooksPath={}", hooks.display());
    e.git(
        &r.work,
        &["-c", &hooks_off, "merge", "-q", "--ff-only", &to],
    );
    assert!(ran.exists(), "git does not look there");
    e.git(&r.work, &["reset", "-q", "--hard", &from]);
    // A junction in its place (to an empty folder elsewhere) is not acm's.
    fs::remove_dir_all(&hooks).unwrap();
    let elsewhere = e.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    junction::create(&elsewhere, &hooks).unwrap();
    assert_eq!(refusal(e.plan("a")).0, UpdateCode::GitFailed);
    fs::remove_dir(&hooks).unwrap();
    // Made again when it is missing; then the update goes through.
    let plan = e.plan("a").unwrap();
    e.apply(&plan).unwrap();
    assert_eq!(e.head(&r.work), to);
}

/// A partial clone (`--filter=blob:none`) is neither checked nor updated
/// (I-1, C-1, C-2): git would fetch what it lacks from the remote on its
/// own, writing to `.git` and using the network where acm says it does
/// not. Nothing is written and the remote's upload program never runs.
#[test]
fn a_partial_clone_is_neither_checked_nor_updated() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.git(&r.up, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file:///{}", r.up.to_str().unwrap().replace('\\', "/"));
    e.git(
        &e.home.join("src"),
        &["clone", "-q", "--filter=blob:none", &url, "partial"],
    );
    let partial = e.home.join("src/partial");
    let upload = e.root.join("uploadpack-ran");
    let s = marker_script(&e.root, "upload.sh", &upload, "exec git-upload-pack \"$@\"");
    e.git(&partial, &["config", "remote.origin.uploadpack", &s]);
    let a = e.skill("a", &partial.join("skills/a"), &partial);
    e.upstream(&r, "skills/a/more.md", "new\n");
    let before = listing(&partial.join(".git"));
    // The list says why, and offers the command to run oneself.
    let resp = scan::scan(&e.paths);
    let info = resp
        .assets
        .iter()
        .find(|x| x.id == a.id)
        .and_then(|x| x.update_info.clone())
        .unwrap();
    assert!(!info.can_check && !info.can_apply, "{info:?}");
    assert!(
        info.reason.as_ref().unwrap().en().contains("partial clone"),
        "{info:?}"
    );
    assert!(info.manual.is_some(), "{info:?}");
    // Even when asked, the check records nothing, and the plan refuses.
    let store = e.check(std::slice::from_ref(&a));
    assert!(store.git.is_empty(), "{store:?}");
    let (code_, _, line) = refusal(e.plan("a"));
    assert_eq!(code_, UpdateCode::NotUpdatable);
    assert!(line.contains("partial clone"), "{line}");
    assert_eq!(before, listing(&partial.join(".git")));
    assert!(!upload.exists(), "the upload program ran");

    // A promisor remote acm cannot see in `.git/config` (an include), and
    // no promisor pack: git still fetches nothing on its own
    // (`GIT_NO_LAZY_FETCH`), and the check finds the remote newer.
    let cfg = fs::read_to_string(partial.join(".git/config")).unwrap();
    let (kept, moved): (Vec<&str>, Vec<&str>) = cfg.lines().partition(|l| {
        let l = l.trim().to_ascii_lowercase();
        !(l.starts_with("promisor") || l.starts_with("partialclonefilter"))
    });
    let inc = e.root.join("promisor.inc");
    let moved: Vec<&str> = moved.iter().map(|l| l.trim()).collect();
    fs::write(&inc, format!("[remote \"origin\"]\n{}\n", moved.join("\n"))).unwrap();
    fs::write(
        partial.join(".git/config"),
        format!(
            "{}\n[include]\n\tpath = {}\n",
            kept.join("\n"),
            inc.to_str().unwrap().replace('\\', "/")
        ),
    )
    .unwrap();
    for f in fs::read_dir(partial.join(".git/objects/pack")).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_some_and(|x| x == "promisor") {
            fs::remove_file(p).unwrap();
        }
    }
    assert!(!acm_core::scan::gitdir::is_partial_clone(
        &partial.join(".git")
    ));
    let before = listing(&partial.join(".git"));
    let rec = e.record(&a);
    assert_eq!(rec.relation, Relation::Behind, "{rec:?}");
    assert_eq!(rec.behind, None, "the commits are not here: {rec:?}");
    assert_eq!(before, listing(&partial.join(".git")), "git fetched");
    assert!(!upload.exists(), "the upload program ran");
}

/// Folders on the way to the files of an update that are links or
/// junctions (W-3): git would follow them and write outside the working
/// tree, so acm refuses (named), also when one appears after the plan.
#[test]
fn nothing_is_written_through_a_junction() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    let from = e.head(&r.work);
    // An untracked junction to a folder outside, where the update adds a file.
    let outside = e.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let data = r.work.join("skills/a/data");
    junction::create(&outside, &data).unwrap();
    e.upstream(&r, "skills/a/data/new.md", "from upstream\n");
    let (code_, paths, line) = refusal(e.plan("a"));
    assert_eq!(code_, UpdateCode::NotUpdatable);
    assert_eq!(paths, ["skills/a/data"]);
    assert!(line.contains("links or junctions"), "{line}");
    fs::remove_dir(&data).unwrap();
    // Planned without it; a junction made after the plan stops the merge.
    let plan = e.plan("a").unwrap();
    junction::create(&outside, &data).unwrap();
    assert_eq!(e.apply(&plan).unwrap_err().code(), "stale");
    assert!(!outside.join("new.md").exists());
    assert_eq!(e.head(&r.work), from);
    fs::remove_dir(&data).unwrap();
    e.apply(&plan).unwrap();
    assert!(r.work.join("skills/a/data/new.md").is_file());

    // A tracked folder moved out and linked back: `status` is clean, and
    // the update changes a file in it.
    let shared_data = e.root.join("shared-data");
    fs::create_dir_all(&shared_data).unwrap();
    fs::write(shared_data.join("new.md"), "from upstream\n").unwrap();
    fs::remove_dir_all(&data).unwrap();
    junction::create(&shared_data, &data).unwrap();
    assert_eq!(e.git(&r.work, &["status", "--porcelain"]), "");
    e.upstream(&r, "skills/a/data/new.md", "v2 from upstream\n");
    let (code_, paths, _) = refusal(e.plan("a"));
    assert_eq!(
        (code_, paths),
        (UpdateCode::NotUpdatable, vec!["skills/a/data".to_string()])
    );
    assert_eq!(
        fs::read_to_string(shared_data.join("new.md")).unwrap(),
        "from upstream\n"
    );
}

/// An update that adds a name that differs only in case from another one
/// (W-4, made on a case-sensitive system): on Windows they are one file,
/// and git would write one over the other while it says it is done.
#[test]
fn names_that_differ_only_in_case_are_refused() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.commit(&r.work, "skills/a/README.md", "README upper\n");
    e.git(&r.work, &["push", "-q"]);
    e.git(&r.other, &["pull", "-q", "--ff-only"]);
    let from = e.head(&r.work);
    // The commit made with plumbing (this clone is on NTFS too).
    let lower = e.root.join("lower.txt");
    fs::write(&lower, "readme lower\n").unwrap();
    let blob = e.git(&r.other, &["hash-object", "-w", lower.to_str().unwrap()]);
    let info = format!("100644,{blob},skills/a/readme.md");
    e.git(&r.other, &["update-index", "--add", "--cacheinfo", &info]);
    let tree = e.git(&r.other, &["write-tree"]);
    let commit = e.git(
        &r.other,
        &["commit-tree", &tree, "-p", "HEAD", "-m", "lower readme"],
    );
    e.git(
        &r.other,
        &["push", "-q", "origin", &format!("{commit}:refs/heads/main")],
    );
    let (code_, paths, line) = refusal(e.plan("a"));
    assert_eq!(code_, UpdateCode::NotUpdatable);
    assert_eq!(paths, ["skills/a/README.md", "skills/a/readme.md"]);
    assert!(line.contains("differ only in case"), "{line}");
    assert_eq!(e.head(&r.work), from);
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/README.md")).unwrap(),
        "README upper\n"
    );
}

/// The branch's own merge options (`branch.<b>.mergeOptions`, which `git
/// merge` reads as if typed) do not apply (W-7): with `--squash` there,
/// the fast-forward still moves `HEAD`.
#[test]
fn the_branchs_own_merge_options_do_not_apply() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.git(&r.work, &["config", "branch.main.mergeOptions", "--squash"]);
    let to = e.upstream(&r, "skills/a/new.md", "new\n");
    let plan = e.plan("a").unwrap();
    let applied = e.apply(&plan).unwrap();
    assert_eq!(e.head(&r.work), to);
    assert_eq!(e.git(&r.work, &["status", "--porcelain"]), "");
    assert!(applied.notes.is_empty(), "{:?}", applied.notes);
}

/// The plan's fetch follows no bundle list (`fetch.bundleURI`, I-2): no
/// `refs/bundles/*` is written before the person confirms; the setting is
/// named, and so are those that start the signature check (C-4).
#[test]
fn the_plans_fetch_writes_no_bundle_refs() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.upstream(&r, "skills/a/new.md", "new\n");
    let bundle = e.root.join("up.bundle");
    e.git(
        &r.other,
        &["bundle", "create", "-q", bundle.to_str().unwrap(), "main"],
    );
    let uri = bundle.to_str().unwrap().replace('\\', "/");
    e.git(&r.work, &["config", "fetch.bundleURI", &uri]);
    e.git(&r.work, &["config", "merge.verifySignatures", "false"]);
    e.git(&r.work, &["config", "gpg.program", "VALUE-SECRET"]);
    let config_before = fs::read_to_string(r.work.join(".git/config")).unwrap();
    let plan = e.plan("a").unwrap();
    let refs = e.git(&r.work, &["for-each-ref", "--format=%(refname)"]);
    assert!(!refs.contains("refs/bundles"), "{refs}");
    assert_eq!(
        fs::read_to_string(r.work.join(".git/config")).unwrap(),
        config_before
    );
    let cautions = texts_en(&plan.update.as_ref().unwrap().cautions);
    for want in [
        "fetch.bundleuri (local)",
        "merge.verifysignatures (local)",
        "gpg.program (local)",
    ] {
        assert!(cautions.contains(want), "{want}: {cautions}");
    }
    assert!(!cautions.contains("SECRET"), "{cautions}");
    // Plain git does follow the bundle list.
    e.git(&r.work, &["fetch", "-q", "origin"]);
    let refs = e.git(&r.work, &["for-each-ref", "--format=%(refname)"]);
    assert!(
        refs.contains("refs/bundles"),
        "the setting is not in effect: {refs}"
    );
}

/// A working tree with commits the remote does not have, and nothing new
/// on the remote: nothing to fast-forward (`git_ahead`, not "diverged").
#[test]
fn a_tree_ahead_of_its_remote_is_refused_as_ahead() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.commit(&r.work, "skills/a/local.md", "mine\n");
    let (code_, _, line) = refusal(e.plan("a"));
    assert_eq!(code_, UpdateCode::GitAhead);
    assert!(line.contains("ahead of the remote"), "{line}");
}

/// The working tree comes to hold a folder that a harness uses (here
/// `$CODEX_HOME`, moved into it): the plan and the command refuse it, as
/// the list does (W-6).
#[test]
fn a_tree_that_holds_a_harness_folder_is_not_updated() {
    let _g = shared();
    let Some(e) = env() else { return };
    let r = e.repos();
    e.skill("a", &r.work.join("skills/a"), &r.work);
    e.commit(&r.work, "codex/config.toml", "model = \"x\"\n");
    e.git(&r.work, &["push", "-q"]);
    e.git(&r.other, &["pull", "-q", "--ff-only"]);
    let from = e.head(&r.work);
    e.upstream(&r, "skills/a/new.md", "new\n");
    let plan = e.plan("a").unwrap();
    let moved = Paths::from_home(&e.home).with_codex_home(r.work.join("codex"));
    let (code_, _, line) = refusal(e.plan_in(&moved, "a", LIMITS, &|| {}));
    assert_eq!(code_, UpdateCode::NotUpdatable);
    assert!(line.contains("~/src/work/codex"), "{line}");
    let err = engine::apply(&moved, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "not_updatable", "{err:?}");
    assert_eq!(e.head(&r.work), from);
}
