//! The lock-file skills (P5): the check against GitHub's file list, the
//! plan of an update (every name, mode and hash checked, the files that
//! change fetched and verified), its application, rollback and restore.
//! GitHub is a scripted fetcher built from repositories in memory (no
//! network); the home is a fake one in a temporary folder. git runs only
//! to compare object ids, in an emptied environment with a temporary home.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use acm_core::market::net::{Fetch, FetchError, FetchOutcome, FetchRequest};
use acm_core::model::{
    Asset, AssetsResponse, Kind, UpdateCode, UpdateInfo, UpdateMethod, UpdateState,
};
use acm_core::paths::Paths;
use acm_core::update::gitobj::{self, Mode, TreeEntry};
use acm_core::update::state::Store;
use acm_core::update::{CheckCtx, CheckPart, GithubBase, UndoScope, UpdateError, lock};
use acm_core::write::engine::{self, Hooks, Plan, PlanKind, Role, Snap};
use acm_core::write::subject::Subject;
use acm_core::write::value_ops::ordered_eq;
use serde_json::{Value, json};

// ---- a scripted GitHub ---------------------------------------------------------------

type Answer = Result<FetchOutcome, FetchError>;

#[derive(Clone)]
enum Route {
    Fixed(Answer),
    /// 200 with an ETag; 304 when that ETag is sent.
    Tagged {
        body: Vec<u8>,
        etag: String,
    },
}

/// Answers by exact URL (unknown URLs: 404) and logs every request.
#[derive(Default)]
struct Mock {
    routes: Mutex<HashMap<String, Route>>,
    log: Mutex<Vec<FetchRequest>>,
}

impl Mock {
    fn set(&self, url: &str, r: Route) {
        self.routes.lock().unwrap().insert(url.to_string(), r);
    }

    fn ok(&self, url: &str, body: &[u8]) {
        self.set(
            url,
            Route::Fixed(Ok(FetchOutcome::Fresh {
                body: body.to_vec(),
                etag: None,
                last_modified: None,
                rate: None,
            })),
        );
    }

    fn fail(&self, url: &str, e: FetchError) {
        self.set(url, Route::Fixed(Err(e)));
    }

    fn forget(&self, url: &str) {
        self.routes.lock().unwrap().remove(url);
    }

    fn take_log(&self) -> Vec<FetchRequest> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

impl Fetch for Mock {
    fn get(&self, req: FetchRequest) -> impl Future<Output = Answer> + Send {
        let answer = match self.routes.lock().unwrap().get(&req.url) {
            Some(Route::Fixed(a)) => a.clone(),
            Some(Route::Tagged { body, etag }) => {
                if req.etag.as_deref() == Some(etag.as_str()) {
                    Ok(FetchOutcome::NotModified { rate: None })
                } else {
                    Ok(FetchOutcome::Fresh {
                        body: body.clone(),
                        etag: Some(etag.clone()),
                        last_modified: None,
                        rate: None,
                    })
                }
            }
            None => Err(FetchError::NotFound),
        };
        self.log.lock().unwrap().push(req);
        async move { answer }
    }
}

const BASE: &str = "http://127.0.0.1:9";
const REPO: &str = "o/r";
const FOLDER: &str = "skills/pdf";
const OLD_COMMIT: &str = "1111111111111111111111111111111111111111";
const NEW_COMMIT: &str = "2222222222222222222222222222222222222222";

fn base() -> GithubBase {
    GithubBase::at(BASE)
}

fn head_url() -> String {
    format!("{BASE}/repos/{REPO}/git/trees/HEAD?recursive=1")
}

fn tree_sha_url(sha: &str) -> String {
    format!("{BASE}/repos/{REPO}/git/trees/{sha}?recursive=1")
}

fn raw(at: &str, path: &str) -> String {
    format!("{BASE}/{REPO}/{at}/{path}")
}

/// A repository in memory: full paths → (mode as listed, bytes).
#[derive(Clone, Default)]
struct Repo(BTreeMap<String, (String, Vec<u8>)>);

impl Repo {
    fn with(mut self, path: &str, body: &str) -> Self {
        self.0
            .insert(path.into(), ("100644".into(), body.as_bytes().to_vec()));
        self
    }

    fn with_bytes(mut self, path: &str, mode: &str, body: Vec<u8>) -> Self {
        self.0.insert(path.into(), (mode.into(), body));
        self
    }

    fn without(mut self, path: &str) -> Self {
        self.0.remove(path);
        self
    }

    /// The id a file has in its tree (a submodule's is the commit it names).
    fn id(mode: &str, body: &[u8]) -> [u8; 20] {
        if mode == "160000" {
            gitobj::parse_hex(std::str::from_utf8(body).unwrap()).unwrap()
        } else {
            gitobj::blob_id(body)
        }
    }

    /// Every folder (`""` the top) and its tree id.
    fn trees(&self) -> BTreeMap<String, String> {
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
            for (p, (mode, body)) in &self.0 {
                if parent(p) == *d {
                    entries.push(TreeEntry {
                        mode: Mode::parse(mode).unwrap_or(Mode::File),
                        name: leaf(p),
                        id: Self::id(mode, body),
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
            let id = gitobj::tree_id(&entries);
            ids.insert(d.clone(), id);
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
            if d.is_empty() {
                continue;
            }
            if let Some(rel) = cut(&d) {
                out.push((
                    rel.clone(),
                    json!({"path": rel, "mode": "040000", "type": "tree", "sha": sha}),
                ));
            }
        }
        for (p, (mode, body)) in &self.0 {
            if let Some(rel) = cut(p) {
                let kind = match mode.as_str() {
                    "160000" => "commit",
                    _ => "blob",
                };
                let mut v = json!({"path": rel, "mode": mode, "type": kind,
                    "sha": gitobj::hex(&Self::id(mode, body))});
                if kind == "blob" {
                    v["size"] = json!(body.len());
                }
                out.push((rel, v));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.into_iter().map(|(_, v)| v).collect()
    }

    fn folder_sha(&self, folder: &str) -> String {
        self.trees()[folder].clone()
    }

    /// The list of the default branch at `commit`.
    fn head_json(&self, commit: &str) -> String {
        json!({"sha": commit, "url": "x", "tree": self.items(""), "truncated": false}).to_string()
    }

    /// The list of the folder `folder` asked by its tree sha.
    fn folder_json(&self, folder: &str) -> String {
        json!({"sha": self.folder_sha(folder), "url": "x", "tree": self.items(folder), "truncated": false})
            .to_string()
    }
}

/// Puts `repo` on the scripted GitHub as the default branch at `commit`:
/// its list (with an ETag), the list of each folder by its sha, and its
/// files at the commit and at `HEAD`.
fn publish(m: &Mock, repo: &Repo, commit: &str) {
    m.set(
        &head_url(),
        Route::Tagged {
            body: repo.head_json(commit).into_bytes(),
            etag: format!("\"{commit}\""),
        },
    );
    for (d, sha) in repo.trees() {
        if !d.is_empty() {
            m.ok(&tree_sha_url(&sha), repo.folder_json(&d).as_bytes());
        }
    }
    for (p, (_, body)) in &repo.0 {
        m.ok(&raw(commit, p), body);
        m.ok(&raw("HEAD", p), body);
    }
}

// ---- a fake home --------------------------------------------------------------------------

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    Home {
        paths: Paths::from_home(&root),
        root,
        _tmp: tmp,
    }
}

impl Home {
    fn skill(&self) -> PathBuf {
        self.paths.shared_skills().join("pdf")
    }

    fn put(&self, rel: &str, body: &[u8]) {
        let p = self.skill().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn read(&self, rel: &str) -> Option<Vec<u8>> {
        fs::read(self.skill().join(rel)).ok()
    }

    fn lock_text(&self) -> String {
        fs::read_to_string(self.paths.skill_lock()).unwrap()
    }

    fn lock_value(&self) -> Value {
        serde_json::from_str(&self.lock_text()).unwrap()
    }
}

fn skill_md(version: &str) -> String {
    format!("---\nname: pdf\ndescription: Reads PDF files\n---\n# {version}\n")
}

/// A lock entry of `pdf` installed at the folder sha `hash`.
fn entry(hash: &str) -> Value {
    json!({
        "source": REPO,
        "sourceType": "github",
        "sourceUrl": "https://github.com/o/r.git",
        "skillPath": "skills/pdf/SKILL.md",
        "commit": OLD_COMMIT,
        "skillFolderHash": hash,
        "installedAt": "2026-01-01T00:00:00.000Z",
        "updatedAt": "2026-01-02T00:00:00.000Z",
        "futureKey": {"kept": true}
    })
}

/// The lock file as the skills tool writes it: 2 spaces, no newline at
/// the end, unknown keys around.
fn write_lock(h: &Home, pdf: Value) {
    let v = json!({
        "version": 3,
        "skills": {
            "other": {"source": "x/y", "sourceType": "github", "skillPath": "skills/other/SKILL.md",
                      "skillFolderHash": "3".repeat(40), "updatedAt": "2026-01-03T00:00:00.000Z"},
            "pdf": pdf
        },
        "dismissed": {"findSkillsPrompt": true},
        "lastSelectedAgents": ["claude-code", "codex"]
    });
    let p = h.paths.skill_lock();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

/// Installs the folder `FOLDER` of `repo` as `~/.agents/skills/pdf`.
fn install(h: &Home, repo: &Repo) {
    for (p, (_, body)) in &repo.0 {
        if let Some(rel) = p.strip_prefix(&format!("{FOLDER}/")) {
            h.put(rel, body);
        }
    }
}

struct Scenario {
    h: Home,
    m: Mock,
    old: Repo,
    new: Repo,
}

fn old_repo() -> Repo {
    Repo::default()
        .with("README.md", "the repository\n")
        .with("skills/pdf/SKILL.md", &skill_md("v1"))
        .with("skills/pdf/scripts/run.py", "print(1)\n")
        .with("skills/pdf/gone.md", "bye\n")
        .with("skills/pdf/same.md", "same\n")
        .with(
            "skills/other/SKILL.md",
            "---\nname: other\ndescription: x\n---\n",
        )
}

fn new_repo() -> Repo {
    old_repo()
        .with("skills/pdf/SKILL.md", &skill_md("v2"))
        .with("skills/pdf/scripts/run.py", "print(2)\n")
        .with("skills/pdf/deep/er/new.md", "new\n")
        .with("skills/pdf/metadata.json", "{\"by\":\"the source\"}")
        .without("skills/pdf/gone.md")
}

/// `old` installed (lock and folder), `new` on GitHub (and `old`'s
/// lists by their sha).
fn scenario(old: Repo, new: Repo) -> Scenario {
    let h = home();
    let m = Mock::default();
    publish(&m, &old, OLD_COMMIT);
    publish(&m, &new, NEW_COMMIT);
    install(&h, &old);
    write_lock(&h, entry(&old.folder_sha(FOLDER)));
    Scenario { h, m, old, new }
}

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
}

/// A fresh scan, with the lock facts of `pdf` (as the scan of unit S will
/// give them) and its method.
fn scan_of(h: &Home) -> (AssetsResponse, Asset) {
    let mut scan = acm_core::scan::scan(&h.paths);
    let pdf = |a: &Asset| a.kind == Kind::Skill && a.name == "pdf";
    let shared = |a: &Asset| {
        a.content_path
            .as_deref()
            .is_some_and(|p| acm_core::update::names::contains(&h.skill(), p))
    };
    let i = scan
        .assets
        .iter()
        .position(|a| pdf(a) && shared(a))
        .or_else(|| scan.assets.iter().position(pdf))
        .expect("the shared skill is listed");
    let v: Value =
        serde_json::from_str(&fs::read_to_string(h.paths.skill_lock()).unwrap()).unwrap();
    let a = &mut scan.assets[i];
    a.upd.lock = Some(lock::entry_facts(
        &h.paths.skill_lock(),
        v["version"].as_u64(),
        "pdf",
        &v["skills"]["pdf"],
        h.skill(),
    ));
    a.update_info = Some(UpdateInfo {
        method: Some(UpdateMethod::SkillLock),
        can_check: true,
        can_apply: true,
        ..UpdateInfo::default()
    });
    let a = a.clone();
    (scan, a)
}

async fn plan_at(s: &Scenario, now: SystemTime) -> Result<Plan, UpdateError> {
    let (scan, a) = scan_of(&s.h);
    let cancel = AtomicBool::new(false);
    let base = base();
    let ctx = CheckCtx {
        paths: &s.h.paths,
        github: &base,
        now,
        cancel: &cancel,
    };
    lock::plan(&ctx, Some(&s.m), &scan, &a).await
}

async fn plan_of(s: &Scenario) -> Result<Plan, UpdateError> {
    plan_at(s, t(0)).await
}

/// The plan's error code and its message in English (`Err` expected).
async fn refusal(s: &Scenario) -> (String, String) {
    refusal_at(s, t(0)).await
}

async fn refusal_at(s: &Scenario, now: SystemTime) -> (String, String) {
    match plan_at(s, now).await {
        Ok(p) => panic!(
            "planned: {:?}",
            p.changes.iter().map(|c| &c.path).collect::<Vec<_>>()
        ),
        Err(e) => (
            e.code().to_string(),
            acm_core::text::Describe::problem(&e)
                .message()
                .en()
                .to_string(),
        ),
    }
}

async fn check_at(h: &Home, m: &Mock, store: &mut Store, now: SystemTime) -> CheckPart {
    let (_, a) = scan_of(h);
    let cancel = AtomicBool::new(false);
    let base = base();
    let ctx = CheckCtx {
        paths: &h.paths,
        github: &base,
        now,
        cancel: &cancel,
    };
    let mut part = CheckPart::default();
    lock::check(&ctx, Some(m), &[&a], store, &mut part).await;
    part
}

fn verdict(h: &Home, store: &Store) -> Option<lock::LockVerdict> {
    let (_, a) = scan_of(h);
    lock::verdict(a.upd.lock.as_ref().unwrap(), store)
}

fn rel_paths(plan: &Plan, root: &Path) -> Vec<(String, &'static str)> {
    plan.changes
        .iter()
        .filter(|c| c.role == Role::File)
        .map(|c| {
            let rel = c
                .path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let what = match (&c.before, &c.after) {
                (Snap::Absent, _) => "create",
                (_, Snap::Absent) => "delete",
                _ => "edit",
            };
            (rel, what)
        })
        .collect()
}

/// Every file under `dir` (relative path → bytes).
fn tree_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                todo.push(e.path());
            } else {
                let rel = e
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(e.path()).unwrap());
            }
        }
    }
    out
}

/// The lock value without the three values an update changes.
fn without_three(v: &Value) -> Value {
    let mut v = v.clone();
    let e = v["skills"]["pdf"].as_object_mut().unwrap();
    for k in ["skillFolderHash", "updatedAt", "commit"] {
        e.shift_remove(k);
    }
    v
}

// ---- the check ------------------------------------------------------------------------------

/// Newer upstream: outdated with the new 7 digits; the same: up to date.
/// Two skills of one repository cost one request.
#[tokio::test]
async fn a_check_compares_the_folder_hash() {
    let s = scenario(old_repo(), new_repo());
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    let log = s.m.take_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].url, head_url());
    let rec = &store.lock["o/r@HEAD"];
    assert_eq!(rec.top.as_deref(), Some(NEW_COMMIT));
    assert_eq!(rec.folders[FOLDER], s.new.folder_sha(FOLDER));
    assert_eq!(rec.error, None);
    let v = verdict(&s.h, &store).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert_eq!(v.latest, Some(s.new.folder_sha(FOLDER)[..7].to_string()));

    // The same version upstream: up to date.
    let same = scenario(old_repo(), old_repo());
    let mut store = Store::default();
    check_at(&same.h, &same.m, &mut store, t(0)).await;
    assert_eq!(verdict(&same.h, &store).unwrap().state, UpdateState::Latest);

    // Two skills of one repository and ref: one request, both recorded.
    let s2 = scenario(old_repo(), new_repo());
    let (_, a) = scan_of(&s2.h);
    let mut b = a.clone();
    b.upd.lock.as_mut().unwrap().skill_path = Some("skills/other/SKILL.md".into());
    let cancel = AtomicBool::new(false);
    let gh = base();
    let ctx = CheckCtx {
        paths: &s2.h.paths,
        github: &gh,
        now: t(0),
        cancel: &cancel,
    };
    let mut store = Store::default();
    lock::check(
        &ctx,
        Some(&s2.m),
        &[&a, &b],
        &mut store,
        &mut CheckPart::default(),
    )
    .await;
    assert_eq!(s2.m.take_log().len(), 1);
    let folders: Vec<&String> = store.lock["o/r@HEAD"].folders.keys().collect();
    assert_eq!(folders, ["skills/other", "skills/pdf"]);

    // After an update outside acm (the lock's hash is the new one), the
    // stored "outdated" no longer holds.
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    write_lock(&s.h, entry(&s.new.folder_sha(FOLDER)));
    assert_eq!(verdict(&s.h, &store).unwrap().state, UpdateState::Latest);
}

/// Within five minutes the list is not asked again; after that it is,
/// with its ETag (a 304 keeps the copy).
#[tokio::test]
async fn a_check_reuses_the_list_for_five_minutes() {
    let s = scenario(old_repo(), new_repo());
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    assert_eq!(s.m.take_log().len(), 1);
    check_at(&s.h, &s.m, &mut store, t(299)).await;
    assert!(s.m.take_log().is_empty());
    check_at(&s.h, &s.m, &mut store, t(301)).await;
    let log = s.m.take_log();
    assert_eq!(log.len(), 1);
    assert_eq!(
        log[0].etag.as_deref(),
        Some(format!("\"{NEW_COMMIT}\"").as_str())
    );
    let v = verdict(&s.h, &store).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert_eq!(v.error, None);
}

/// The failures a check records: a folder the list lacks, a list cut
/// short, too large, not found; a broken network keeps what was found
/// before (a stale copy is not an answer).
#[tokio::test]
async fn a_check_records_why_it_failed() {
    // The folder is gone from the source.
    let s = scenario(
        old_repo(),
        old_repo()
            .without("skills/pdf/SKILL.md")
            .without("skills/pdf/scripts/run.py")
            .without("skills/pdf/gone.md")
            .without("skills/pdf/same.md"),
    );
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    assert_eq!(store.lock["o/r@HEAD"].folders[FOLDER], lock::MISSING);
    let v = verdict(&s.h, &store).unwrap();
    assert_eq!(v.state, UpdateState::Unchecked);
    assert_eq!(v.error.as_deref(), Some("folder_missing"));
    assert!(
        lock::problem("folder_missing")
            .unwrap()
            .en()
            .contains("not found")
    );

    let cases: Vec<(Answer, &str)> = vec![
        (
            Ok(FetchOutcome::Fresh {
                body: json!({"sha": NEW_COMMIT, "tree": [], "truncated": true})
                    .to_string()
                    .into_bytes(),
                etag: None,
                last_modified: None,
                rate: None,
            }),
            "too_large",
        ),
        (Err(FetchError::TooLarge), "too_large"),
        (Err(FetchError::NotFound), "not_found"),
        (Err(FetchError::Status(500)), "fetch_failed"),
        (
            Ok(FetchOutcome::Fresh {
                body: b"<html>".to_vec(),
                etag: None,
                last_modified: None,
                rate: None,
            }),
            "fetch_failed",
        ),
    ];
    for (answer, code) in cases {
        let s = scenario(old_repo(), new_repo());
        s.m.set(&head_url(), Route::Fixed(answer));
        let mut store = Store::default();
        check_at(&s.h, &s.m, &mut store, t(0)).await;
        assert_eq!(
            store.lock["o/r@HEAD"].error.as_deref(),
            Some(code),
            "{code}"
        );
        let v = verdict(&s.h, &store).unwrap();
        assert_eq!(v.state, UpdateState::Unchecked, "{code}");
        assert!(lock::problem(code).is_some(), "{code}");
    }

    // A broken network after a good check: the copy of the cache is not
    // used, the earlier answer stays and the failure is recorded.
    let s = scenario(old_repo(), new_repo());
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    s.m.fail(&head_url(), FetchError::Network);
    check_at(&s.h, &s.m, &mut store, t(3600)).await;
    let v = verdict(&s.h, &store).unwrap();
    assert_eq!(v.state, UpdateState::Available);
    assert_eq!(v.error.as_deref(), Some("fetch_failed"));
    assert_eq!(v.checked_at, acm_core::scan::util::iso8601(t(0)));

    // Without a fetcher (the network is not used): recorded, nothing asked.
    let s = scenario(old_repo(), new_repo());
    let (_, a) = scan_of(&s.h);
    let cancel = AtomicBool::new(false);
    let b = base();
    let ctx = CheckCtx {
        paths: &s.h.paths,
        github: &b,
        now: t(0),
        cancel: &cancel,
    };
    let mut store = Store::default();
    lock::check::<Mock>(&ctx, None, &[&a], &mut store, &mut CheckPart::default()).await;
    assert_eq!(
        store.lock["o/r@HEAD"].error.as_deref(),
        Some("fetch_failed")
    );
    // Cancelled: nothing more is asked.
    cancel.store(true, Ordering::Relaxed);
    let mut store = Store::default();
    lock::check(
        &ctx,
        Some(&s.m),
        &[&a],
        &mut store,
        &mut CheckPart::default(),
    )
    .await;
    assert!(s.m.take_log().is_empty());
    assert!(store.lock.is_empty());
}

/// A rate limit (a 403 with none left, or a 429): GitHub is not asked again
/// before the reset (else the retry-after, else a minute), by checks and
/// plans alike.
#[tokio::test]
async fn a_rate_limit_stops_the_questions_until_it_is_reset() {
    let s = scenario(old_repo(), new_repo());
    let reset = 1_800_000_000 + 600;
    s.m.fail(
        &head_url(),
        FetchError::RateLimited {
            status: 403,
            remaining: Some(0),
            reset: Some(reset),
            retry_after: None,
        },
    );
    let mut store = Store::default();
    let part = check_at(&s.h, &s.m, &mut store, t(0)).await;
    assert_eq!(s.m.take_log().len(), 1);
    let until = acm_core::scan::util::iso8601(t(600));
    assert_eq!(store.github.rate_limited_until, until);
    let rate = part.github.expect("the report says so");
    assert_eq!(rate.remaining, Some(0));
    assert_eq!(rate.reset_at, until);
    assert_eq!(
        store.lock["o/r@HEAD"].error.as_deref(),
        Some("rate_limited")
    );

    // Before the reset: not asked.
    publish(&s.m, &s.new, NEW_COMMIT);
    let part = check_at(&s.h, &s.m, &mut store, t(60)).await;
    assert!(s.m.take_log().is_empty());
    assert!(part.github.is_some());
    assert_eq!(lock::rate_limited_until(&store, t(60)), Some(t(600)));
    // After it: asked, and the limit is forgotten.
    check_at(&s.h, &s.m, &mut store, t(601)).await;
    assert_eq!(s.m.take_log().len(), 1);
    assert_eq!(store.github.rate_limited_until, None);
    assert_eq!(verdict(&s.h, &store).unwrap().state, UpdateState::Available);

    // A 429 without any header: a minute.
    let s = scenario(old_repo(), new_repo());
    s.m.fail(
        &head_url(),
        FetchError::RateLimited {
            status: 429,
            remaining: None,
            reset: None,
            retry_after: None,
        },
    );
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    assert_eq!(
        store.github.rate_limited_until,
        acm_core::scan::util::iso8601(t(60))
    );
    // A plan says so too (its own store is the skeleton's: the limit of a
    // plan comes back as the error).
    let e = plan_of(&s).await.unwrap_err();
    assert_eq!(e.code(), "rate_limited");
    let UpdateError::RateLimited { until } = e else {
        panic!("{e:?}")
    };
    assert_eq!(until, acm_core::scan::util::iso8601(t(60)));
}

// ---- the plan and its application ---------------------------------------------------------

/// The update rewrites the folder (a new subfolder included), leaves the
/// person's file and `metadata.json` alone, removes the file the source
/// removed, and edits three values of the lock file last; the rest of the
/// lock file is kept to the byte. A check afterwards finds it up to date;
/// the backup restores the folder and the three values.
#[tokio::test]
async fn an_update_rewrites_the_folder_and_three_lock_values() {
    let s = scenario(old_repo(), new_repo());
    s.h.put("mine.txt", b"my notes\n");
    let root = s.h.skill();
    let before_files = tree_of(&root);
    let before_lock = s.h.lock_text();

    let plan = plan_of(&s).await.unwrap();
    assert_eq!(plan.kind, PlanKind::Update);
    assert_eq!(plan.title.ja(), "「pdf」を更新する");
    assert_eq!(plan.title.en(), "Update “pdf”");
    assert_eq!(plan.dir_roots, vec![root.clone()]);
    assert_eq!(
        rel_paths(&plan, &root),
        vec![
            ("SKILL.md".to_string(), "edit"),
            ("deep/er/new.md".to_string(), "create"),
            ("scripts/run.py".to_string(), "edit"),
            ("gone.md".to_string(), "delete"),
        ]
    );
    let last = plan.changes.last().unwrap();
    assert_eq!(last.role, Role::Config);
    assert_eq!(last.path, s.h.paths.skill_lock());
    let info = plan.update.as_ref().unwrap();
    assert_eq!(info.method, UpdateMethod::SkillLock);
    assert_eq!(info.undo, UndoScope::Full);
    assert_eq!(info.from, s.old.folder_sha(FOLDER)[..7]);
    assert_eq!(info.to, s.new.folder_sha(FOLDER)[..7]);
    assert_eq!(info.origin, "o/r");
    let folder = info.folder.as_ref().unwrap();
    assert_eq!(folder.root, root);
    assert_eq!(folder.kept, vec!["mine.txt".to_string()]);
    assert!(folder.overwritten_local.is_empty());
    assert_eq!(folder.executables, vec!["scripts/run.py".to_string()]);
    // GitHub: the list now and the installed version's; the three files.
    let hosts: Vec<(&str, Option<u32>)> = info
        .network
        .iter()
        .map(|n| (n.host.as_str(), n.count))
        .collect();
    assert_eq!(hosts, vec![("127.0.0.1", Some(2)), ("127.0.0.1", Some(3))]);
    assert!(
        info.cautions
            .iter()
            .any(|c| c.en() == "Do not run the skills CLI at the same time")
    );
    let Some(Subject::Update(sub)) = &plan.subject else {
        panic!("{:?}", plan.subject)
    };
    let undo = sub.lock.as_ref().unwrap();
    assert_eq!(undo.skill_folder_hash, s.old.folder_sha(FOLDER));
    assert_eq!(undo.updated_at.as_deref(), Some("2026-01-02T00:00:00.000Z"));
    assert_eq!(undo.commit.as_deref(), Some(OLD_COMMIT));
    assert_eq!(undo.commit_after.as_deref(), Some("skillPath"));
    assert!(undo.entry.as_deref().unwrap().contains("futureKey"));
    assert_eq!(
        sub.created_dirs,
        vec![root.join("deep"), root.join("deep").join("er")]
    );
    assert_eq!(sub.dir_roots, vec![root.clone()]);
    let raws: Vec<String> =
        s.m.take_log()
            .into_iter()
            .map(|q| q.url)
            .filter(|u| u.contains(NEW_COMMIT))
            .collect();
    assert_eq!(raws.len(), 3, "pinned to the commit: {raws:?}");

    let done = engine::apply(&s.h.paths, &plan, &Hooks::default()).unwrap();
    assert_eq!(s.h.read("SKILL.md").unwrap(), skill_md("v2").as_bytes());
    assert_eq!(s.h.read("scripts/run.py").unwrap(), b"print(2)\n");
    assert_eq!(s.h.read("deep/er/new.md").unwrap(), b"new\n");
    assert_eq!(s.h.read("same.md").unwrap(), b"same\n");
    assert_eq!(s.h.read("mine.txt").unwrap(), b"my notes\n");
    assert_eq!(s.h.read("gone.md"), None);
    assert_eq!(s.h.read("metadata.json"), None, "never written");
    assert_eq!(
        done.outcome.as_ref().unwrap().to.as_deref(),
        Some(&s.new.folder_sha(FOLDER)[..7])
    );

    // The lock file: three values, the rest as it was (order, indent, no
    // newline at the end, unknown keys).
    let after = s.h.lock_text();
    let v: Value = serde_json::from_str(&after).unwrap();
    let pdf = &v["skills"]["pdf"];
    assert_eq!(pdf["skillFolderHash"], s.new.folder_sha(FOLDER));
    assert!(pdf.get("commit").is_none());
    let at = pdf["updatedAt"].as_str().unwrap();
    assert_eq!(at.len(), "2027-01-15T08:00:00.000Z".len(), "{at}");
    assert!(at.ends_with('Z') && at.as_bytes()[19] == b'.', "{at}");
    let before: Value = serde_json::from_str(&before_lock).unwrap();
    assert!(ordered_eq(&without_three(&before), &without_three(&v)));
    assert!(!after.ends_with('\n'));
    assert!(
        after.contains("\n  \"skills\": {\n    \"other\": {"),
        "{after}"
    );
    let keys: Vec<&String> = pdf.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "source",
            "sourceType",
            "sourceUrl",
            "skillPath",
            "skillFolderHash",
            "installedAt",
            "updatedAt",
            "futureKey"
        ]
    );

    // Checked again: up to date.
    let mut store = Store::default();
    check_at(&s.h, &s.m, &mut store, t(0)).await;
    assert_eq!(verdict(&s.h, &store).unwrap().state, UpdateState::Latest);

    // The backup puts the folder back to the byte and the three values
    // (the rest as it is).
    let r = engine::plan_restore(&s.h.paths, &done.backup_id).unwrap();
    engine::apply(&s.h.paths, &r, &Hooks::default()).unwrap();
    assert_eq!(tree_of(&root), before_files);
    let back = s.h.lock_value();
    let pdf = &back["skills"]["pdf"];
    assert_eq!(pdf["skillFolderHash"], s.old.folder_sha(FOLDER));
    assert_eq!(pdf["commit"], OLD_COMMIT);
    assert_eq!(pdf["updatedAt"], "2026-01-02T00:00:00.000Z");
    assert!(ordered_eq(&without_three(&before), &without_three(&back)));
}

/// The person's changes: a file the source changed too is overwritten and
/// named (also a file of theirs where the source adds one); a file the
/// source removed is kept when it was changed here; a copy with Windows
/// line endings counts as unchanged; a file only changed here stays.
#[tokio::test]
async fn changes_here_are_named_or_kept() {
    let old = old_repo()
        .with("skills/pdf/a.md", "a1\n")
        .with("skills/pdf/b.md", "b1\n")
        .with("skills/pdf/c.md", "c1\nline\n")
        .with("skills/pdf/e.md", "e1\n");
    let new = old
        .clone()
        .with("skills/pdf/SKILL.md", &skill_md("v2"))
        .with("skills/pdf/a.md", "a2\n")
        .without("skills/pdf/b.md")
        .with("skills/pdf/c.md", "c2\n")
        .with("skills/pdf/d.md", "d-upstream\n")
        .without("skills/pdf/e.md");
    let s = scenario(old, new);
    s.h.put("a.md", b"a-mine\n");
    s.h.put("b.md", b"b-mine\n");
    s.h.put("c.md", b"c1\r\nline\r\n");
    s.h.put("d.md", b"d-mine\n");
    s.h.put("e.md", b"e1\r\n");
    s.h.put("same.md", b"same, but changed here\n");
    let plan = plan_of(&s).await.unwrap();
    let root = s.h.skill();
    assert_eq!(
        rel_paths(&plan, &root),
        vec![
            ("SKILL.md".to_string(), "edit"),
            ("a.md".to_string(), "edit"),
            ("c.md".to_string(), "edit"),
            ("d.md".to_string(), "edit"),
            ("e.md".to_string(), "delete"),
        ]
    );
    let folder = plan.update.as_ref().unwrap().folder.as_ref().unwrap();
    assert_eq!(
        folder.overwritten_local,
        vec!["a.md".to_string(), "d.md".to_string()]
    );
    assert_eq!(folder.kept, vec!["b.md".to_string()]);
    let warned: Vec<bool> = plan
        .changes
        .iter()
        .filter(|c| c.role == Role::File)
        .map(|c| c.warning.is_some())
        .collect();
    assert_eq!(warned, vec![false, true, false, true, false]);
    engine::apply(&s.h.paths, &plan, &Hooks::default()).unwrap();
    assert_eq!(s.h.read("a.md").unwrap(), b"a2\n");
    assert_eq!(s.h.read("b.md").unwrap(), b"b-mine\n");
    assert_eq!(s.h.read("c.md").unwrap(), b"c2\n");
    assert_eq!(s.h.read("d.md").unwrap(), b"d-upstream\n");
    assert_eq!(s.h.read("e.md"), None);
    assert_eq!(s.h.read("same.md").unwrap(), b"same, but changed here\n");
}

/// A failed write puts everything back, the new subfolders included;
/// a lock file changed after the plan stops it before anything is written.
#[tokio::test]
async fn a_failed_update_leaves_nothing_behind() {
    let s = scenario(old_repo(), new_repo());
    let root = s.h.skill();
    let before = tree_of(&root);
    let lock_before = s.h.lock_text();
    let plan = plan_of(&s).await.unwrap();
    let lock_file = s.h.paths.skill_lock();
    let hooks = Hooks {
        fail_put: Some(Box::new(move |p: &Path| p == lock_file)),
        ..Hooks::default()
    };
    let e = engine::apply(&s.h.paths, &plan, &hooks).unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(tree_of(&root), before);
    assert!(!root.join("deep").exists(), "the folders it made are gone");
    assert_eq!(s.h.lock_text(), lock_before);

    // The skills tool wrote the lock file in the meantime.
    let plan = plan_of(&s).await.unwrap();
    fs::write(
        s.h.paths.skill_lock(),
        lock_before.replace("2026-01-03", "2026-01-04"),
    )
    .unwrap();
    let e = engine::apply(&s.h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(e.code(), "stale");
    assert_eq!(tree_of(&root), before);
}

/// A blob that does not match its sha is asked once more by the ref; when
/// that one does not match either, the source changed meanwhile.
#[tokio::test]
async fn fetched_files_are_checked_against_their_sha() {
    let s = scenario(old_repo(), new_repo());
    s.m.ok(&raw(NEW_COMMIT, "skills/pdf/scripts/run.py"), b"tampered");
    let plan = plan_of(&s).await.unwrap();
    let log: Vec<String> = s.m.take_log().into_iter().map(|q| q.url).collect();
    assert!(
        log.contains(&raw("HEAD", "skills/pdf/scripts/run.py")),
        "{log:?}"
    );
    let c = plan
        .changes
        .iter()
        .find(|c| c.path.ends_with("run.py"))
        .unwrap();
    assert_eq!(c.after, Snap::File(b"print(2)\n".to_vec()));

    s.m.ok(&raw("HEAD", "skills/pdf/scripts/run.py"), b"moved on");
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "upstream_changed");
    assert!(
        msg.contains("The source changed while acm was fetching it"),
        "{msg}"
    );
    assert!(msg.contains("scripts/run.py"), "{msg}");

    // A file that cannot be fetched at all.
    s.m.fail(
        &raw(NEW_COMMIT, "skills/pdf/scripts/run.py"),
        FetchError::Timeout,
    );
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "fetch_failed");
    assert!(msg.contains("“scripts/run.py”"), "{msg}");
    // What failed, then why, as sentences of their own: the reason (a
    // whole sentence) does not go in parentheses (U-3).
    let lines = |e: &UpdateError| -> Vec<(String, String)> {
        acm_core::text::Describe::problem(e)
            .lines
            .iter()
            .map(|t| (t.ja().to_string(), t.en().to_string()))
            .collect()
    };
    let e = plan_of(&s).await.unwrap_err();
    assert_eq!(
        lines(&e),
        [
            (
                "GitHub から「scripts/run.py」を取得できませんでした。".to_string(),
                "acm could not get “scripts/run.py” from GitHub.".to_string()
            ),
            (
                "時間内に応答がありませんでした。".to_string(),
                "No response came in time.".to_string()
            ),
        ]
    );
    let s = scenario(old_repo(), new_repo());
    s.m.fail(&head_url(), FetchError::Status(500));
    let e = plan_of(&s).await.unwrap_err();
    assert_eq!(
        lines(&e),
        [
            (
                "GitHub からファイルの一覧を取得できませんでした。".to_string(),
                "acm could not get the file list from GitHub.".to_string()
            ),
            (
                "取得できませんでした(HTTP 500)。".to_string(),
                "Could not fetch it (HTTP 500).".to_string()
            ),
        ]
    );
}

/// When the installed version's list is gone (a rewritten history),
/// nothing is removed and the plan says it cannot tell local changes.
#[tokio::test]
async fn without_the_installed_list_nothing_is_removed() {
    let s = scenario(old_repo(), new_repo());
    s.m.forget(&tree_sha_url(&s.old.folder_sha(FOLDER)));
    let plan = plan_of(&s).await.unwrap();
    let root = s.h.skill();
    assert!(rel_paths(&plan, &root).iter().all(|(_, w)| *w != "delete"));
    let info = plan.update.as_ref().unwrap();
    assert!(
        info.folder
            .as_ref()
            .unwrap()
            .kept
            .contains(&"gone.md".to_string())
    );
    assert!(
        info.cautions
            .iter()
            .any(|c| c.en().contains("cannot tell which files were changed here"))
    );
}

/// The installed version's list is fetched once and then reused for good.
#[tokio::test]
async fn the_installed_list_is_asked_once() {
    let s = scenario(old_repo(), new_repo());
    plan_of(&s).await.unwrap();
    s.m.take_log();
    plan_at(&s, t(10_000)).await.unwrap();
    let log: Vec<String> = s.m.take_log().into_iter().map(|q| q.url).collect();
    assert!(
        !log.contains(&tree_sha_url(&s.old.folder_sha(FOLDER))),
        "{log:?}"
    );
}

/// What the source may hold that acm refuses to write.
#[tokio::test]
async fn unsafe_sources_are_refused() {
    let lfs = "version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 12\n";
    let cases: Vec<(Repo, &str, &str)> = vec![
        (
            new_repo().with_bytes("skills/pdf/link", "120000", b"../../secret".to_vec()),
            "link",
            "is a link",
        ),
        (
            new_repo().with_bytes("skills/pdf/sub", "160000", "4".repeat(40).into_bytes()),
            "unsupported",
            "submodule",
        ),
        (
            new_repo().with("skills/pdf/a\\b.md", "x"),
            "unsupported",
            "holds a \\",
        ),
        (
            new_repo().with("skills/pdf/CON.md", "x"),
            "unsupported",
            "Windows reserves",
        ),
        (
            new_repo().with("skills/pdf/x.", "x"),
            "unsupported",
            "ends with a dot",
        ),
        (
            new_repo().with("skills/pdf/PROGRA~1", "x"),
            "unsupported",
            "short name",
        ),
        (
            new_repo().with("skills/pdf/a:b", "x"),
            "unsupported",
            "does not allow",
        ),
        (
            new_repo()
                .with("skills/pdf/Notes.md", "x")
                .with("skills/pdf/notes.md", "y"),
            "unsupported",
            "differ only in case",
        ),
        (
            new_repo().with("skills/pdf/.env.example", "KEY=1\n"),
            "denied",
            "may hold credentials",
        ),
        (
            new_repo().with("skills/pdf/big.bin", lfs),
            "unsupported",
            "Git LFS pointer",
        ),
        (
            new_repo().with("skills/pdf/a/b/c/d/e/f/g/h/i.md", "deep"),
            "unsupported",
            "levels deep",
        ),
        (
            new_repo().with(&format!("skills/pdf/{}.md", "n".repeat(201)), "long"),
            "unsupported",
            "longer than 200",
        ),
        (
            new_repo().with_bytes("skills/pdf/odd", "100664", b"x".to_vec()),
            "unsupported",
            "mode 100664",
        ),
    ];
    for (repo, code, why) in cases {
        let s = scenario(old_repo(), repo);
        let (got, msg) = refusal(&s).await;
        assert_eq!(got, code, "{why}: {msg}");
        assert!(msg.contains(why), "{why}: {msg}");
        // Nothing was written.
        assert_eq!(s.h.read("SKILL.md").unwrap(), skill_md("v1").as_bytes());
    }
    // A path of 8 parts is fine.
    let s = scenario(
        old_repo(),
        new_repo().with("skills/pdf/a/b/c/d/e/f/g/h.md", "ok"),
    );
    plan_of(&s).await.unwrap();

    // The names of the installed version's list are checked the same way.
    let s = scenario(old_repo(), new_repo());
    let old_sha = s.old.folder_sha(FOLDER);
    let bad = json!({"sha": old_sha, "truncated": false, "tree": [
        {"path": "..\\..\\x", "mode": "100644", "type": "blob", "sha": gitobj::EMPTY_BLOB, "size": 0}
    ]});
    s.m.ok(&tree_sha_url(&old_sha), bad.to_string().as_bytes());
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "unsupported");
    assert!(msg.contains("holds a \\"), "{msg}");
}

/// A folder that a removal leaves empty stays (this version does not
/// remove empty folders).
#[tokio::test]
async fn emptied_folders_are_left() {
    let s = scenario(old_repo(), new_repo().without("skills/pdf/scripts/run.py"));
    let plan = plan_of(&s).await.unwrap();
    engine::apply(&s.h.paths, &plan, &Hooks::default()).unwrap();
    let scripts = s.h.skill().join("scripts");
    assert!(scripts.is_dir());
    assert_eq!(fs::read_dir(&scripts).unwrap().count(), 0);
}

/// Names that only differ in case: changed in case alone by the new
/// version, or against a file that is only here.
#[tokio::test]
async fn case_only_names_are_refused() {
    let old = old_repo().with("skills/pdf/Readme.md", "r\n");
    let new = new_repo().with("skills/pdf/README.md", "r2\n");
    let s = scenario(old, new);
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "unsupported");
    assert!(msg.contains("in case only"), "{msg}");

    let s = scenario(
        old_repo(),
        new_repo().with("skills/pdf/notes.md", "upstream\n"),
    );
    s.h.put("Notes.md", b"mine\n");
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "unsupported");
    assert!(
        msg.contains("“Notes.md” here and “notes.md” in the source"),
        "{msg}"
    );

    // A folder here named in another case.
    let s = scenario(old_repo(), new_repo());
    fs::create_dir_all(s.h.skill().join("Deep")).unwrap();
    let (code, _) = refusal(&s).await;
    assert_eq!(code, "unsupported");
}

/// A list whose entries do not build its folder's tree is not used.
#[tokio::test]
async fn a_list_that_does_not_match_its_hash_is_refused() {
    let s = scenario(old_repo(), new_repo());
    let mut v: Value = serde_json::from_str(&s.new.head_json(NEW_COMMIT)).unwrap();
    for it in v["tree"].as_array_mut().unwrap() {
        if it["path"] == "skills/pdf/scripts/run.py" {
            it["sha"] = json!(gitobj::hex(&gitobj::blob_id(b"other")));
        }
    }
    s.m.ok(&head_url(), v.to_string().as_bytes());
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(
        msg.contains("does not match the hash of its folder"),
        "{msg}"
    );
}

/// The limits: files that change, the size of one, the bytes held.
#[tokio::test]
async fn the_limits_are_kept() {
    let mut many = new_repo();
    for i in 0..300 {
        many = many.with(&format!("skills/pdf/many/{i}.md"), "x");
    }
    let s = scenario(old_repo(), many);
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "too_large");
    assert!(
        msg.contains("more than the 300 acm updates at once"),
        "{msg}"
    );

    let s = scenario(
        old_repo(),
        new_repo().with_bytes(
            "skills/pdf/big.bin",
            "100644",
            vec![b'x'; 5 * 1024 * 1024 + 1],
        ),
    );
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "too_large");
    assert!(msg.contains("up to 5 MiB"), "{msg}");

    let s = scenario(
        old_repo(),
        new_repo()
            .with_bytes(
                "skills/pdf/one.bin",
                "100644",
                vec![b'1'; 4 * 1024 * 1024 + 1],
            )
            .with_bytes("skills/pdf/two.bin", "100644", vec![b'2'; 4 * 1024 * 1024]),
    );
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "too_large");
    assert!(msg.contains("more than 8 MiB"), "{msg}");
}

/// The new SKILL.md must keep its name and have a description.
#[tokio::test]
async fn the_new_skill_md_keeps_its_name() {
    let s = scenario(
        old_repo(),
        new_repo().with(
            "skills/pdf/SKILL.md",
            "---\nname: pdf-tools\ndescription: x\n---\n",
        ),
    );
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(msg.contains("from “pdf” to “pdf-tools”"), "{msg}");
    let s = scenario(
        old_repo(),
        new_repo().with("skills/pdf/SKILL.md", "---\nname: pdf\n---\n"),
    );
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(msg.contains("lacks a name or a description"), "{msg}");
    let s = scenario(old_repo(), new_repo().without("skills/pdf/SKILL.md"));
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(msg.contains("has no SKILL.md"), "{msg}");
}

/// A change of a lock entry, and the part of the reason it gives.
type EntryCase = (fn(&mut Value), &'static str);

/// The lock entries and folders acm does not update.
#[tokio::test]
async fn what_acm_does_not_update() {
    let with = |change: fn(&mut Value)| {
        let s = scenario(old_repo(), new_repo());
        let mut e = entry(&s.old.folder_sha(FOLDER));
        change(&mut e);
        write_lock(&s.h, e);
        s
    };
    let cases: Vec<EntryCase> = vec![
        (
            |e| e["skillName"] = json!("pdf-alias"),
            "under another name",
        ),
        (
            |e| e["installMode"] = json!("copy"),
            "installed it as a copy",
        ),
        (
            |e| e["skillPath"] = json!("SKILL.md"),
            "top of its repository",
        ),
        (
            |e| {
                e.as_object_mut().unwrap().shift_remove("sourceType");
            },
            "did not install it from GitHub",
        ),
        (
            |e| e["sourceType"] = json!("local"),
            "did not install it from GitHub",
        ),
        (|e| e["ref"] = json!("feature/x"), "ref holds"),
    ];
    for (change, why) in cases {
        let s = with(change);
        let (code, msg) = refusal(&s).await;
        assert_eq!(code, "not_updatable", "{why}");
        assert!(msg.contains(why), "{why}: {msg}");
        assert!(s.m.take_log().is_empty(), "{why}: nothing asked");
    }
    // Version 2 of the lock file.
    let s = scenario(old_repo(), new_repo());
    fs::write(
        s.h.paths.skill_lock(),
        s.h.lock_text().replace("\"version\": 3", "\"version\": 2"),
    )
    .unwrap();
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(msg.contains("not version 3"), "{msg}");

    // The folder holds `.git`.
    let s = scenario(old_repo(), new_repo());
    fs::create_dir_all(s.h.skill().join(".git")).unwrap();
    let (_, msg) = refusal(&s).await;
    assert!(msg.contains("holds a .git"), "{msg}");

    // The canonical folder is a junction.
    let s = scenario(old_repo(), new_repo());
    let real = s.h.root.join("elsewhere");
    fs::rename(s.h.skill(), &real).unwrap();
    junction::create(&real, s.h.skill()).unwrap();
    let (_, msg) = refusal(&s).await;
    assert!(msg.contains("its folder is a link or behind one"), "{msg}");

    // The lock file is a link of its own (where this account may make
    // one).
    let s = scenario(old_repo(), new_repo());
    if engine::can_create_file_links(&s.h.paths) {
        let real = s.h.root.join("real-lock.json");
        fs::rename(s.h.paths.skill_lock(), &real).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&real, s.h.paths.skill_lock()).unwrap();
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(&real, s.h.paths.skill_lock()).unwrap();
        let (_, msg) = refusal(&s).await;
        assert!(msg.contains("lock file is a link or behind one"), "{msg}");
    } else {
        eprintln!("file links cannot be made here: that case is skipped");
    }

    // `~/.agents` is a junction: the lock file is behind it.
    let s = scenario(old_repo(), new_repo());
    let real = s.h.root.join("real-agents");
    fs::rename(s.h.root.join(".agents"), &real).unwrap();
    junction::create(&real, s.h.root.join(".agents")).unwrap();
    let (_, msg) = refusal(&s).await;
    assert!(msg.contains("lock file is a link or behind one"), "{msg}");

    // Lock files in two places (`$XDG_STATE_HOME` and the default).
    let s = scenario(old_repo(), new_repo());
    let state = s.h.root.join("state");
    let paths = Paths::from_home(&s.h.root).with_state_home(&state);
    fs::create_dir_all(state.join("skills")).unwrap();
    fs::copy(s.h.paths.skill_lock(), paths.skill_lock()).unwrap();
    let (_, mut a) = scan_of(&s.h);
    a.upd.lock.as_mut().unwrap().file = paths.skill_lock();
    let why = lock::apply_refusal(&paths, a.upd.lock.as_ref().unwrap()).unwrap();
    assert!(
        why.en().contains("lock files in two places"),
        "{}",
        why.en()
    );
}

/// The network is not used: nothing is asked and the plan says why.
#[tokio::test]
async fn without_the_network_there_is_no_plan() {
    let s = scenario(old_repo(), new_repo());
    let (scan, a) = scan_of(&s.h);
    let cancel = AtomicBool::new(false);
    let b = base();
    let ctx = CheckCtx {
        paths: &s.h.paths,
        github: &b,
        now: t(0),
        cancel: &cancel,
    };
    let e = lock::plan::<Mock>(&ctx, None, &scan, &a).await.unwrap_err();
    assert_eq!(e.code(), "fetch_failed");
    s.m.fail(&head_url(), FetchError::NotFound);
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_found");
    assert!(msg.contains("may be private or deleted"), "{msg}");
    publish(&s.m, &s.old, OLD_COMMIT);
    let (code, msg) = refusal(&s).await;
    assert_eq!(code, "not_updatable");
    assert!(msg.contains("already up to date"), "{msg}");
    // The folder is gone from the source (asked again after five minutes).
    let gone = Repo::default().with("README.md", "x");
    publish(&s.m, &gone, NEW_COMMIT);
    let (code, _) = refusal_at(&s, t(301)).await;
    assert_eq!(code, "folder_missing");
}

/// A harness with a copy of its own (the skills tool copies when it cannot
/// link, without `installMode`) is not reached: the plan says so.
#[tokio::test]
async fn a_copy_of_a_harness_is_named() {
    let s = scenario(old_repo(), new_repo());
    let copy = s.h.paths.claude_skills().join("pdf");
    fs::create_dir_all(&copy).unwrap();
    fs::write(copy.join("SKILL.md"), skill_md("v1")).unwrap();
    let plan = plan_of(&s).await.unwrap();
    let info = plan.update.as_ref().unwrap();
    assert!(
        info.cautions.iter().any(|c| c.en()
            == "~/.claude/skills/pdf is a copy for Claude Code, so this update does not change it"),
        "{:?}",
        info.cautions.iter().map(|c| c.en()).collect::<Vec<_>>()
    );
}

// ---- git's object ids against git itself -----------------------------------------------------

/// Runs git in an emptied environment with a temporary home (no system or
/// global settings of the person), in `dir`. `None` when git is missing.
fn git(dir: &Path, home: &Path, args: &[&str], input: &[u8]) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("git");
    cmd.env_clear();
    for k in acm_core::cli::KEPT_VARS {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.env("PATH", std::env::var_os("PATH")?)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_CEILING_DIRECTORIES", home)
        .env("LC_ALL", "C")
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    child.stdin.take()?.write_all(input).ok()?;
    let out = child.wait_with_output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[test]
fn object_ids_are_git_s() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(home.join(".gitconfig"), "").unwrap();
    if git(&home, &home, &["init", "-q", "repo"], b"").is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    let blobs: [&[u8]; 4] = [b"", b"hello\n", b"a\r\nb\r\n", &[0, 159, 146, 150]];
    for b in blobs {
        let got = git(&repo, &home, &["hash-object", "--stdin"], b).unwrap();
        assert_eq!(got, gitobj::hex(&gitobj::blob_id(b)));
    }
    // A tree whose order is git's own (a file `a.txt`, a folder `a`, a
    // file `ab`, an executable `Z`).
    let f = gitobj::blob_id(b"x");
    let sub = gitobj::tree_id(&[TreeEntry {
        mode: Mode::File,
        name: "in.md".into(),
        id: f,
    }]);
    let input = format!(
        "100644 blob {f}\tab\n040000 tree {s}\ta\n100644 blob {f}\ta.txt\n100755 blob {f}\tZ\n",
        f = gitobj::hex(&f),
        s = gitobj::hex(&sub)
    );
    let got = git(&repo, &home, &["mktree", "--missing"], input.as_bytes()).unwrap();
    let mine = gitobj::tree_id(&[
        TreeEntry {
            mode: Mode::File,
            name: "ab".into(),
            id: f,
        },
        TreeEntry {
            mode: Mode::Tree,
            name: "a".into(),
            id: sub,
        },
        TreeEntry {
            mode: Mode::File,
            name: "a.txt".into(),
            id: f,
        },
        TreeEntry {
            mode: Mode::Exec,
            name: "Z".into(),
            id: f,
        },
    ]);
    assert_eq!(got, gitobj::hex(&mine));
    let empty = git(&repo, &home, &["mktree"], b"").unwrap();
    assert_eq!(empty, gitobj::EMPTY_TREE);
}

/// A code of the updates the plans give is one the wire knows.
#[test]
fn the_codes_are_known() {
    for c in [
        "too_large",
        "folder_missing",
        "upstream_changed",
        "rate_limited",
        "fetch_failed",
        "not_updatable",
    ] {
        assert!(UpdateCode::parse(c).is_some(), "{c}");
    }
}
