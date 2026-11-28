//! The update check of skills whose real folder is in a git working tree
//! (P5, `update::git`), with the real git. Skipped when git is not on
//! `PATH`.
//!
//! Nothing here reaches the real profile: every repository is in a fake
//! home under cargo's folder for test files; acm's git runs with the fake
//! home's emptied environment ([`Paths::git_env`]), and the git that builds
//! the repositories with an emptied one as well (a temporary `HOME`, no
//! system settings, a temporary global settings file, and a ceiling that
//! keeps it from looking for a repository above the test's folder). Remotes
//! are bare repositories in the fake home, or a server on `127.0.0.1`.
//!
//! One test runs acm's git for a "real" home (acm's environment inherited)
//! and so changes this process's environment first (a temporary profile,
//! and variables a calling session could have set); it holds [`ENV`] for
//! writing, every other test holds it for reading.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock, RwLock, RwLockReadGuard};
use std::time::{Duration, SystemTime};

use acm_core::cli::{self, KEPT_VARS};
use acm_core::model::{Asset, GitFacts, Kind, UpdateCode, UpdateState};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::update::git::{self, GitLimits};
use acm_core::update::state::{GitRecord, Relation, Store};
use acm_core::update::{CheckCtx, CheckPart, GithubBase};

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
    output: 1024 * 1024,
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
