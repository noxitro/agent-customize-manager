//! Shared helpers for the integration tests.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use acm_app::rawhttp::{self, Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::cli::{self, KEPT_VARS};
use acm_core::market::net::Policy;
use acm_core::paths::Paths;
use acm_core::update::GithubBase;
use acm_core::update::gitobj::{self, Mode, TreeEntry};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const RELAUNCH_SECRET: &str = "test-relaunch-secret-0123456789abcdef";

/// The home of [`start`]: a directory that does not exist, shared by every
/// test that uses it. Nothing may write there (a test that saves
/// something, such as the preferences, uses a home of its own).
pub fn absent_home() -> PathBuf {
    std::env::temp_dir().join("acm-test-home-that-does-not-exist")
}

/// Starts an in-process server on a random 127.0.0.1 port. Its home is a
/// directory that does not exist (the scan only reads, so it stays absent).
pub async fn start(idle: Duration) -> RunningServer {
    start_with_home(idle, Paths::from_home(absent_home())).await
}

/// Starts an in-process server that scans `paths`. The marketplace may not
/// reach any host (tests never use the network).
pub async fn start_with_home(idle: Duration, paths: Paths) -> RunningServer {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    server::start_with_policy(
        listener,
        RELAUNCH_SECRET.to_string(),
        idle,
        paths,
        Policy::deny_all(),
    )
    .await
    .unwrap()
}

/// Starts an in-process server whose updates ask `github` (a local
/// stand-in) and nothing else; the marketplace reaches no host.
pub async fn start_with_github(
    idle: Duration,
    paths: Paths,
    github: &GithubStandIn,
    options: server::Options,
) -> RunningServer {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    server::start_with_options(
        listener,
        RELAUNCH_SECRET.to_string(),
        idle,
        paths,
        Policy::deny_all(),
        server::Options {
            github: Some(github.github()),
            github_policy: Some(github.policy()),
            ..options
        },
    )
    .await
    .unwrap()
}

pub async fn send(port: u16, req: Request<'_>) -> Response {
    rawhttp::send(port, &req, TIMEOUT).await.unwrap()
}

/// Redeems `code` and returns the `name=value` part of the session cookie.
pub async fn login(port: u16, code: &str) -> String {
    let path = format!("/?code={code}");
    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 303, "code exchange: {}", res.text());
    let set_cookie = res.header("set-cookie").expect("Set-Cookie");
    set_cookie.split(';').next().unwrap().trim().to_string()
}

pub fn json(res: &Response) -> serde_json::Value {
    serde_json::from_slice(&res.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", res.text()))
}

// ---- a stand-in for GitHub (the updates of the lock-file skills, P5) ---------------

/// One answer of the stand-in.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Waits this long before it answers.
    pub delay: Duration,
    /// Answers 304 to a request that sends it back (`If-None-Match`).
    pub etag: Option<String>,
}

impl Answer {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Answer {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            delay: Duration::ZERO,
            etag: None,
        }
    }

    pub fn status(status: u16) -> Self {
        Answer {
            status,
            ..Answer::ok(Vec::new())
        }
    }

    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_string(), v.into()));
        self
    }

    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    pub fn tagged(mut self, etag: &str) -> Self {
        self.etag = Some(etag.to_string());
        self
    }
}

/// A local HTTP server in the place of `api.github.com` and
/// `raw.githubusercontent.com`: it answers by exact path (with its query),
/// 404 otherwise, and remembers every path it was asked.
pub struct GithubStandIn {
    pub port: u16,
    routes: Arc<Mutex<HashMap<String, Answer>>>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl GithubStandIn {
    pub async fn start() -> GithubStandIn {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes: Arc<Mutex<HashMap<String, Answer>>> = Arc::default();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let (r, s) = (routes.clone(), seen.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (routes, seen) = (r.clone(), s.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf).into_owned();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let sent_tag = head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("if-none-match")
                            .then(|| v.trim().to_string())
                    });
                    seen.lock().unwrap().push(path.clone());
                    let answer = routes.lock().unwrap().get(&path).cloned();
                    let answer = answer.unwrap_or_else(|| Answer::status(404));
                    if !answer.delay.is_zero() {
                        tokio::time::sleep(answer.delay).await;
                    }
                    let not_modified = answer.etag.is_some() && answer.etag == sent_tag;
                    let (status, body) = if not_modified {
                        (304, Vec::new())
                    } else {
                        (answer.status, answer.body.clone())
                    };
                    let mut out = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
                    for (k, v) in &answer.headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    if let Some(t) = &answer.etag {
                        out.push_str(&format!("ETag: {t}\r\n"));
                    }
                    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
                    let mut out = out.into_bytes();
                    out.extend_from_slice(&body);
                    let _ = sock.write_all(&out).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        GithubStandIn { port, routes, seen }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn github(&self) -> GithubBase {
        GithubBase::at(&self.base())
    }

    /// Plain http to this port, and nothing else.
    pub fn policy(&self) -> Policy {
        Policy::loopback_for_tests(self.port)
    }

    pub fn set(&self, path: &str, a: Answer) {
        self.routes.lock().unwrap().insert(path.to_string(), a);
    }

    /// Every path asked so far.
    pub fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// How many requests asked a path that contains `part`.
    pub fn asked(&self, part: &str) -> usize {
        self.seen().iter().filter(|p| p.contains(part)).count()
    }

    /// Puts `repo` up as the default branch of `slug` (`owner/repo`) at
    /// `commit`: its list (with an ETag), the list of each folder by its
    /// sha, and its files at the commit.
    pub fn publish(&self, slug: &str, repo: &Repo, commit: &str) {
        self.set(
            &tree_path(slug, "HEAD"),
            Answer::ok(repo.head_json(commit)).tagged(&format!("\"{commit}\"")),
        );
        for (d, sha) in repo.trees() {
            if !d.is_empty() {
                self.set(&tree_path(slug, &sha), Answer::ok(repo.folder_json(&d)));
            }
        }
        for (p, (_, body)) in &repo.0 {
            self.set(&format!("/{slug}/{commit}/{p}"), Answer::ok(body.clone()));
        }
    }
}

/// The path of GitHub's file list of `tree` (a ref or a sha) in `slug`.
pub fn tree_path(slug: &str, tree: &str) -> String {
    format!("/repos/{slug}/git/trees/{tree}?recursive=1")
}

/// A repository in memory: full paths → (mode as listed, bytes).
#[derive(Debug, Clone, Default)]
pub struct Repo(pub BTreeMap<String, (String, Vec<u8>)>);

impl Repo {
    pub fn with(self, path: &str, body: &str) -> Self {
        self.with_bytes(path, body.as_bytes().to_vec())
    }

    pub fn with_bytes(mut self, path: &str, body: Vec<u8>) -> Self {
        self.0.insert(path.into(), ("100644".into(), body));
        self
    }

    pub fn without(mut self, path: &str) -> Self {
        self.0.remove(path);
        self
    }

    /// Every folder (`""` the top) and its tree id.
    pub fn trees(&self) -> BTreeMap<String, String> {
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        dirs.insert(String::new());
        for p in self.0.keys() {
            for (i, _) in p.match_indices('/') {
                dirs.insert(p[..i].to_string());
            }
        }
        let mut by_depth: Vec<String> = dirs.into_iter().collect();
        by_depth.sort_by_key(|d| {
            std::cmp::Reverse(d.matches('/').count() + usize::from(!d.is_empty()))
        });
        let parent = |p: &str| {
            p.rsplit_once('/')
                .map_or(String::new(), |(a, _)| a.to_string())
        };
        let leaf = |p: &str| {
            p.rsplit_once('/')
                .map_or(p.to_string(), |(_, b)| b.to_string())
        };
        let mut ids: BTreeMap<String, [u8; 20]> = BTreeMap::new();
        for d in &by_depth {
            let mut entries: Vec<TreeEntry> = Vec::new();
            for (p, (_, body)) in &self.0 {
                if parent(p) == *d {
                    entries.push(TreeEntry {
                        mode: Mode::File,
                        name: leaf(p),
                        id: gitobj::blob_id(body),
                    });
                }
            }
            for (sub, id) in &ids {
                if !sub.is_empty() && parent(sub) == *d {
                    entries.push(TreeEntry {
                        mode: Mode::Tree,
                        name: leaf(sub),
                        id: *id,
                    });
                }
            }
            ids.insert(d.clone(), gitobj::tree_id(&entries));
        }
        ids.into_iter().map(|(k, v)| (k, gitobj::hex(&v))).collect()
    }

    /// The entries GitHub lists under `under` (`""`: all), with paths
    /// relative to it.
    fn items(&self, under: &str) -> Vec<Value> {
        let cut = |p: &str| -> Option<String> {
            if under.is_empty() {
                Some(p.to_string())
            } else {
                p.strip_prefix(&format!("{under}/")).map(str::to_string)
            }
        };
        let mut out: Vec<(String, Value)> = Vec::new();
        for (d, sha) in self.trees() {
            if let Some(rel) = cut(&d).filter(|_| !d.is_empty()) {
                out.push((
                    rel.clone(),
                    json!({"path": rel, "mode": "040000", "type": "tree", "sha": sha}),
                ));
            }
        }
        for (p, (mode, body)) in &self.0 {
            if let Some(rel) = cut(p) {
                out.push((
                    rel.clone(),
                    json!({"path": rel, "mode": mode, "type": "blob",
                        "sha": gitobj::hex(&gitobj::blob_id(body)), "size": body.len()}),
                ));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.into_iter().map(|(_, v)| v).collect()
    }

    pub fn folder_sha(&self, folder: &str) -> String {
        self.trees()[folder].clone()
    }

    /// The list of the default branch at `commit`.
    pub fn head_json(&self, commit: &str) -> String {
        json!({"sha": commit, "url": "x", "tree": self.items(""), "truncated": false}).to_string()
    }

    /// The list of the folder `folder` asked by its tree sha.
    pub fn folder_json(&self, folder: &str) -> String {
        json!({"sha": self.folder_sha(folder), "url": "x", "tree": self.items(folder), "truncated": false})
            .to_string()
    }
}

/// The `SKILL.md` of the skill `name` at `version`.
pub fn skill_md(name: &str, version: &str) -> String {
    format!("---\nname: {name}\ndescription: The {name} skill\n---\n# {version}\n")
}

/// The lock entry of a skill installed by the skills tool from the default
/// branch of `slug`, at the folder `folder` whose tree sha is `hash`.
pub fn lock_entry(slug: &str, folder: &str, hash: &str) -> Value {
    json!({
        "source": slug,
        "sourceType": "github",
        "sourceUrl": format!("https://github.com/{slug}.git"),
        "skillPath": format!("{folder}/SKILL.md"),
        "commit": "1111111111111111111111111111111111111111",
        "skillFolderHash": hash,
        "installedAt": "2026-01-01T00:00:00.000Z",
        "updatedAt": "2026-01-02T00:00:00.000Z"
    })
}

/// Writes the lock file of `paths` with `skills` (key → entry), as the
/// skills tool does (2 spaces, no newline at the end).
pub fn write_lock(paths: &Paths, skills: &[(&str, Value)]) {
    let mut map = serde_json::Map::new();
    for (k, v) in skills {
        map.insert(k.to_string(), v.clone());
    }
    let v = json!({"version": 3, "skills": map, "dismissed": {"findSkillsPrompt": true}});
    let p = paths.skill_lock();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

/// Installs the folder `folder` of `repo` as `~/.agents/skills/<name>`.
pub fn install(paths: &Paths, name: &str, repo: &Repo, folder: &str) {
    let root = paths.shared_skills().join(name);
    for (p, (_, body)) in &repo.0 {
        if let Some(rel) = p.strip_prefix(&format!("{folder}/")) {
            let f = root.join(rel);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
    }
}

// ---- git working trees reached through links (the updates by git, P5c) ------------

/// A fake home for the updates by git, under cargo's folder for test files
/// (outside the profile), and the git that builds its repositories. That
/// git runs with an emptied environment: the fake home as `HOME`, no system
/// settings, the fake home's `.gitconfig` as the global ones, and a ceiling
/// that keeps it from looking for a repository above the test's folder.
/// acm's own git runs with the fake home's environment (`Paths::git_env`).
/// The remotes are bare repositories in the fake home: nothing reaches the
/// network, and the real home and its git settings are never read.
pub struct GitHome {
    _tmp: tempfile::TempDir,
    /// The test's folder (the fake home is `root/home`).
    pub root: PathBuf,
    pub home: PathBuf,
    pub paths: Paths,
    git: PathBuf,
}

/// The repositories of [`GitHome::repos`].
pub struct GitRepos {
    /// The bare remote (`~/remotes/up.git`).
    pub up: PathBuf,
    /// The working tree the skills `a` and `b` are read from (`~/src/work`).
    pub work: PathBuf,
    /// Another clone of `up` (`~/src/other`), where new commits are made.
    pub other: PathBuf,
}

impl GitHome {
    /// `None` (the test is skipped, and says so) when git is not on `PATH`.
    pub fn new(prefix: &str) -> Option<GitHome> {
        let Ok(spec) = cli::resolve_in("git", &cli::SearchEnv::from_process()) else {
            eprintln!("git が見つからないため飛ばします");
            return None;
        };
        let tmp = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .unwrap();
        // As it is (not `\\?\`: git does not read settings files given so).
        let root = tmp.path().to_path_buf();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            "[user]\n\tname = acm test\n\temail = acm-test\n\
             [init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n",
        )
        .unwrap();
        let paths = Paths::from_home(&home);
        Some(GitHome {
            _tmp: tmp,
            root,
            home,
            paths,
            git: spec.program,
        })
    }

    /// git in `dir` with the emptied environment (see the type's docs).
    pub fn raw(&self, dir: &Path, args: &[&str]) -> Output {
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

    /// [`GitHome::raw`] that must succeed; its output.
    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.raw(dir, args);
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    pub fn head(&self, dir: &Path) -> String {
        self.git(dir, &["rev-parse", "HEAD"])
    }

    /// A commit of `file` with `text` in `dir`.
    pub fn commit(&self, dir: &Path, file: &str, text: &str) {
        let p = dir.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", file]);
    }

    /// The bare remote, the working tree with the skills `a` and `b`
    /// (pushed, tracking `origin/main`), read by Claude Code through the
    /// junctions `~/.claude/skills/a` and `b`, and another clone.
    pub fn repos(&self) -> GitRepos {
        let up = self.home.join("remotes").join("up.git");
        let src = self.home.join("src");
        std::fs::create_dir_all(&up).unwrap();
        std::fs::create_dir_all(&src).unwrap();
        self.git(&up, &["init", "-q", "--bare", "-b", "main"]);
        let work = src.join("work");
        std::fs::create_dir_all(&work).unwrap();
        self.git(&work, &["init", "-q", "-b", "main"]);
        self.commit(&work, "skills/a/SKILL.md", &skill_md("a", "v1"));
        self.commit(&work, "skills/b/SKILL.md", &skill_md("b", "v1"));
        self.git(&work, &["remote", "add", "origin", up.to_str().unwrap()]);
        self.git(&work, &["push", "-q", "-u", "origin", "main"]);
        self.git(&src, &["clone", "-q", up.to_str().unwrap(), "other"]);
        for name in ["a", "b"] {
            let link = self.home.join(".claude").join("skills").join(name);
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            junction::create(work.join("skills").join(name), &link).unwrap();
        }
        GitRepos {
            up,
            work,
            other: src.join("other"),
        }
    }

    /// A commit of `file` with `text` in the other clone, pushed; the new
    /// commit.
    pub fn upstream(&self, r: &GitRepos, file: &str, text: &str) -> String {
        self.commit(&r.other, file, text);
        self.git(&r.other, &["push", "-q"]);
        self.head(&r.other)
    }
}

// ---- plugins updated by the official CLIs (P5d) -------------------------------------

/// The Claude Code plugins of [`PluginHome`] (`<name>@market`, 1.0.0): the
/// names choose the stand-in's answer (see `cli_stub/stub.js`).
pub const CLAUDE_PLUGINS: [&str; 10] = [
    "demo", "uptodate", "skipped", "failed", "shown", "nojson", "liar", "extra", "enabled",
    "leaves",
];

/// The Copilot plugins (`<name>@cmarket`, 0.1.0), named apart from Claude
/// Code's (the stand-in reads the start of the name only).
pub const COPILOT_PLUGINS: [&str; 6] = [
    "cplug",
    "uptodate-c",
    "failed-c",
    "broken-c",
    "purge-c",
    "enabled-c",
];

/// A fake home with plugins of Claude Code and Copilot, under cargo's
/// folder for test files (outside the profile), and the stand-in CLIs on
/// its CLI path (a folder in the fake home, then node's; installed by the
/// test's `cli_stub::install`, a module each test loads once). Claude Code's
/// marketplace has a local copy where `demo` is at 1.1.0 (with hooks, an
/// MCP server, a dependency and a `bin` folder); Copilot has a directory
/// marketplace whose plugin's copy its CLI may clear (`dplug@dirmkt`).
/// Nothing here starts a real CLI or reaches the network.
pub struct PluginHome {
    _tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub paths: Paths,
    /// The stand-ins' folder.
    pub stub: PathBuf,
}

fn write_json(path: &Path, v: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(v).unwrap()).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

impl PluginHome {
    /// `install` puts the stand-ins in a folder and returns the test `PATH`
    /// (`cli_stub::install`).
    pub fn new(prefix: &str, install: fn(&Path) -> std::ffi::OsString) -> PluginHome {
        let tmp = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .unwrap();
        let home = tmp.path().join("home");
        let stub = home.join("stub-bin");
        let path = install(&stub);
        let paths = Paths::from_home(&home).with_cli_path(path);
        let h = PluginHome {
            _tmp: tmp,
            home,
            paths,
            stub,
        };

        // ---- Claude Code ----
        let mut installed = json!({"version": 2, "plugins": {}});
        let mut enabled = json!({});
        for name in CLAUDE_PLUGINS {
            let key = format!("{name}@market");
            let dir = h.h(&format!(".claude/plugins/cache/market/{name}/1.0.0"));
            write_json(
                &dir.join(".claude-plugin/plugin.json"),
                &json!({"name": name, "version": "1.0.0", "description": format!("The {name} plugin")}),
            );
            installed["plugins"][&key] = json!([{
                "scope": "user", "installPath": dir, "version": "1.0.0",
                "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z",
                "gitCommitSha": "0123456789abcdef0123456789abcdef01234567"
            }]);
            enabled[&key] = json!(true);
        }
        write_json(&h.paths.claude_installed_plugins(), &installed);
        write_json(
            &h.paths.claude_settings(),
            &json!({"enabledPlugins": enabled}),
        );
        let copy = h.h(".claude/plugins/marketplaces/market");
        write_json(
            &copy.join(".claude-plugin/marketplace.json"),
            &json!({"name": "market", "plugins": [{"name": "demo", "source": "./plugins/demo"}]}),
        );
        let demo = copy.join("plugins/demo");
        write_json(
            &demo.join(".claude-plugin/plugin.json"),
            &json!({"name": "demo", "version": "1.1.0", "dependencies": ["left-pad"]}),
        );
        write_json(&demo.join("hooks/hooks.json"), &json!({"hooks": {}}));
        write_json(
            &demo.join(".mcp.json"),
            &json!({"mcpServers": {"demo-server": {"command": "node"}}}),
        );
        std::fs::create_dir_all(demo.join("bin")).unwrap();
        std::fs::write(demo.join("bin/demo-tool"), "#!/bin/sh\n").unwrap();
        write_json(
            &h.paths.claude_known_marketplaces(),
            &json!({"market": {"source": {"source": "github", "repo": "owner/market"},
                               "installLocation": copy, "lastUpdated": "2026-11-20T10:00:00.000Z"}}),
        );

        // ---- Copilot ----
        let mut enabled = json!({"dplug@dirmkt": true});
        for name in COPILOT_PLUGINS {
            write_json(
                &h.h(&format!(
                    ".copilot/installed-plugins/cmarket/{name}/plugin.json"
                )),
                &json!({"name": name, "version": "0.1.0", "description": format!("The {name} plugin")}),
            );
            enabled[format!("{name}@cmarket")] = json!(true);
        }
        write_json(
            &h.h(".copilot/installed-plugins/dirmkt/dplug/plugin.json"),
            &json!({"name": "dplug", "version": "0.1.0"}),
        );
        write_json(
            &h.paths.copilot_settings(),
            &json!({
                "enabledPlugins": enabled,
                "extraKnownMarketplaces": {
                    "cmarket": {"source": {"source": "github", "repo": "owner/cmarket"}},
                    "dirmkt": {"source": {"source": "directory", "path": h.h("dirmkt")}}
                }
            }),
        );
        h
    }

    pub fn h(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    /// A log the stand-ins write next to their scripts.
    pub fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.stub.join("node_modules/stub").join(name)).unwrap_or_default()
    }

    /// How many times a stand-in was started.
    pub fn calls(&self) -> usize {
        self.log("calls.log").lines().count()
    }

    /// The runs the stand-ins recorded: folder, arguments and the variables
    /// acm sets.
    pub fn runs(&self) -> Vec<Value> {
        self.log("runs.log")
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The version in Claude Code's user record of `key`.
    pub fn claude_version(&self, key: &str) -> Value {
        read_json(&self.paths.claude_installed_plugins())["plugins"][key][0]["version"].clone()
    }

    /// The version in Copilot's manifest of `name@cmarket`.
    pub fn copilot_version(&self, name: &str) -> Value {
        read_json(&self.h(&format!(
            ".copilot/installed-plugins/cmarket/{name}/plugin.json"
        )))["version"]
            .clone()
    }

    /// Makes the stand-in `claude` wait `ms` milliseconds before it does
    /// anything (a slow CLI): its script loads the stand-in's after that
    /// time, under the same name and in the same folder.
    pub fn slow_claude(&self, ms: u64) {
        let pkg = self.stub.join("node_modules/stub");
        std::fs::rename(pkg.join("claude.js"), pkg.join("claude-now.js")).unwrap();
        std::fs::write(
            pkg.join("claude.js"),
            format!("'use strict';\nsetTimeout(() => require('./claude-now.js'), {ms});\n"),
        )
        .unwrap();
    }
}

/// Every file under `dir` with its size and time of change.
pub fn listing(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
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

/// Every file of a `.git` folder but its objects.
pub fn without_objects(dot_git: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let objects = dot_git.join("objects");
    listing(dot_git)
        .into_iter()
        .filter(|(p, ..)| !p.starts_with(&objects))
        .collect()
}

/// Every file under `dir` (relative path with `/` → bytes).
pub fn tree_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                todo.push(p);
            } else {
                let rel = p
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    out
}
