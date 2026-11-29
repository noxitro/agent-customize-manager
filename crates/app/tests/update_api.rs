//! The update API (P5) over HTTP: checking (one asset or all, and stopping
//! a check), the update plans of the lock-file skills, of the git working
//! trees and of the plugins (by their official CLIs), their application
//! (the guarded writes, the fast-forward, or the CLI), the backups and the
//! restore plans of updates (the undo of a git update with `reset --keep`,
//! the refusal of a CLI's), the plans held, and `updates.json`.
//!
//! GitHub is a local stand-in (`common::GithubStandIn`), reached through
//! the server's own network client with a policy of that port only; the
//! homes are fake ones in temporary folders. The git working trees are
//! real ones in a fake home under cargo's folder for test files
//! (`common::GitHome`), their remotes bare repositories in the same home,
//! and every git (the tests' and acm's) runs in an emptied environment with
//! that home's settings only. The plugins are updated by the stand-in CLIs
//! of `crates/core/tests/cli_stub` (`common::PluginHome`). Nothing reaches
//! another host, nothing reads the real home or its git settings, and no
//! real official CLI is started.

#[path = "../../core/tests/cli_stub/mod.rs"]
mod cli_stub;
mod common;
#[path = "../../core/tests/fixture/mod.rs"]
mod fixture;

use std::io::{BufRead, BufReader};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use acm_app::rawhttp::{Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::paths::Paths;
use acm_core::update::git::short;
use acm_core::update::gitobj;
use acm_core::write::engine::{Hooks, Manifest, PlanKind};
use acm_core::write::subject::{GitUndo, Subject, UpdateSubject};
use common::{
    Answer, GitHome, GithubStandIn, PluginHome, Repo, install, json, listing, lock_entry, login,
    send, skill_md, start_with_github, tree_of, tree_path, without_objects, write_lock,
};
use serde_json::{Value, json as j};
use tokio::io::AsyncWriteExt;

const LONG: Duration = Duration::from_secs(600);
const SLUG: &str = "o/r";
const OLD: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const NEW: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";
const SKILLS: [&str; 3] = ["pdf", "docx", "xlsx"];

struct Client {
    port: u16,
    cookie: String,
}

impl Client {
    async fn new(srv: &RunningServer) -> Client {
        let cookie = login(srv.port, &srv.initial_code).await;
        Client {
            port: srv.port,
            cookie,
        }
    }

    async fn get(&self, path: &str) -> Response {
        send(
            self.port,
            Request::new("GET", path, self.port).header("Cookie", self.cookie.clone()),
        )
        .await
    }

    async fn post(&self, path: &str, body: &Value) -> Response {
        self.post_bytes(path, serde_json::to_vec(body).unwrap())
            .await
    }

    async fn post_bytes(&self, path: &str, bytes: Vec<u8>) -> Response {
        let mut req = Request::new("POST", path, self.port)
            .header("Cookie", self.cookie.clone())
            .header("Origin", format!("http://127.0.0.1:{}", self.port))
            .header("Content-Type", "application/json");
        req.body = Box::leak(bytes.into_boxed_slice());
        send(self.port, req).await
    }

    async fn post_empty(&self, path: &str) -> Response {
        send(
            self.port,
            Request::new("POST", path, self.port)
                .header("Cookie", self.cookie.clone())
                .header("Origin", format!("http://127.0.0.1:{}", self.port)),
        )
        .await
    }

    async fn assets(&self) -> Value {
        let res = self.get("/api/assets").await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)
    }

    /// The listed skill `name`.
    async fn skill(&self, name: &str) -> Value {
        self.assets().await["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == "skill" && a["name"] == name)
            .unwrap_or_else(|| panic!("skill {name}"))
            .clone()
    }

    async fn id_of(&self, name: &str) -> String {
        self.skill(name).await["id"].as_str().unwrap().to_string()
    }

    async fn check(&self, body: &Value) -> Value {
        let res = self.post("/api/updates/check", body).await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)
    }

    async fn plan_of(&self, name: &str) -> Response {
        let id = self.id_of(name).await;
        self.post("/api/update-plans", &j!({"assetId": id})).await
    }

    async fn plan(&self, name: &str) -> Value {
        let res = self.plan_of(name).await;
        assert_eq!(res.status, 200, "{name}: {}", res.text());
        json(&res)
    }

    async fn apply(&self, plan: &Value) -> Response {
        let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
        self.post(&path, &j!({"digest": plan["digest"]})).await
    }

    async fn backups(&self) -> Vec<Value> {
        let res = self.get("/api/backups").await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)["backups"].as_array().unwrap().clone()
    }
}

/// The repository as installed, and as it is now on the stand-in.
fn old_repo() -> Repo {
    let mut r = Repo::default().with("README.md", "the repository\n");
    for s in SKILLS {
        r = r.with(&format!("skills/{s}/SKILL.md"), &skill_md(s, "v1"));
    }
    r.with("skills/pdf/scripts/run.py", "print(1)\n")
        .with("skills/pdf/gone.md", "bye\n")
}

fn new_repo() -> Repo {
    let mut r = old_repo()
        .with("skills/pdf/scripts/run.py", "print(2)\n")
        .with("skills/pdf/deep/new.md", "new\n")
        .without("skills/pdf/gone.md");
    for s in SKILLS {
        r = r.with(&format!("skills/{s}/SKILL.md"), &skill_md(s, "v2"));
    }
    r
}

struct Scenario {
    _tmp: tempfile::TempDir,
    paths: Paths,
    gh: GithubStandIn,
    old: Repo,
    new: Repo,
}

impl Scenario {
    fn skill_dir(&self, name: &str) -> PathBuf {
        self.paths.shared_skills().join(name)
    }

    fn lock(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.paths.skill_lock()).unwrap()).unwrap()
    }

    fn store(&self) -> Option<Value> {
        let bytes = std::fs::read(self.paths.updates_state()).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap())
    }

    fn new_sha(&self, name: &str) -> String {
        self.new.folder_sha(&format!("skills/{name}"))
    }

    fn old_sha(&self, name: &str) -> String {
        self.old.folder_sha(&format!("skills/{name}"))
    }
}

/// The three skills installed from `old_repo` (lock and folders), the
/// stand-in serving `new_repo` as the default branch (and the lists of
/// `old_repo` by their sha).
async fn scenario() -> Scenario {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let paths = Paths::from_home(&home);
    let (old, new) = (old_repo(), new_repo());
    let gh = GithubStandIn::start().await;
    gh.publish(SLUG, &old, OLD);
    gh.publish(SLUG, &new, NEW);
    let mut entries = Vec::new();
    for s in SKILLS {
        let folder = format!("skills/{s}");
        install(&paths, s, &old, &folder);
        entries.push((s, lock_entry(SLUG, &folder, &old.folder_sha(&folder))));
    }
    write_lock(&paths, &entries);
    Scenario {
        _tmp: tmp,
        paths,
        gh,
        old,
        new,
    }
}

async fn serve(s: &Scenario) -> (RunningServer, Client) {
    serve_with(s, server::Options::default()).await
}

async fn serve_with(s: &Scenario, options: server::Options) -> (RunningServer, Client) {
    let srv = start_with_github(LONG, s.paths.clone(), &s.gh, options).await;
    let c = Client::new(&srv).await;
    (srv, c)
}

/// The skill's lock entry, the three values only.
fn three(lock: &Value, name: &str) -> (Value, Value, Value) {
    let e = &lock["skills"][name];
    (
        e["skillFolderHash"].clone(),
        e["updatedAt"].clone(),
        e["commit"].clone(),
    )
}

// ---- the whole way ---------------------------------------------------------------------

/// The list asks no one; a check marks the skill outdated (and is not asked
/// again within five minutes); the plan, its application, the backup and
/// its restore, with `updates.json` following along.
#[tokio::test]
async fn a_lock_skill_is_checked_updated_and_restored() {
    let s = scenario().await;
    let (_srv, c) = serve(&s).await;
    let lock_before = std::fs::read(s.paths.skill_lock()).unwrap();
    let files_before = tree_of(&s.skill_dir("pdf"));

    // The list: the method and what a check asks, without asking.
    let pdf = c.skill("pdf").await;
    assert_eq!(pdf["update"], "unchecked", "{pdf}");
    let info = &pdf["updateInfo"];
    assert_eq!(info["method"], "skillLock", "{pdf}");
    assert_eq!(info["canCheck"], true);
    assert_eq!(info["canApply"], true);
    assert_eq!(info["current"], gitobj::short(&s.old_sha("pdf")));
    assert_eq!(info["origin"], SLUG);
    assert!(s.gh.seen().is_empty(), "the list asked {:?}", s.gh.seen());
    assert!(s.store().is_none(), "the list wrote updates.json");

    // A check of everything: one request for the repository.
    let report = c.check(&j!({})).await;
    assert_eq!(report["available"], 3, "{report}");
    assert_eq!(report["latest"], 0, "{report}");
    assert_eq!(report["failed"], 0, "{report}");
    assert!(report["checkedAt"].as_str().unwrap().ends_with('Z'));
    assert!(report.get("cancelled").is_none(), "{report}");
    assert_eq!(s.gh.seen(), vec![tree_path(SLUG, "HEAD")]);
    let store = s.store().expect("updates.json");
    assert_eq!(store["version"], 1);
    assert_eq!(
        store["lock"]["o/r@HEAD"]["folders"]["skills/pdf"],
        s.new_sha("pdf")
    );
    let pdf = c.skill("pdf").await;
    assert_eq!(pdf["update"], "available", "{pdf}");
    assert_eq!(
        pdf["updateInfo"]["latest"],
        gitobj::short(&s.new_sha("pdf"))
    );
    assert!(pdf["checkedAt"].is_string(), "{pdf}");
    let list = c.assets().await;
    assert!(list["updates"]["checkedAt"].is_string(), "{list}");
    assert_eq!(list["updates"]["githubQueries"], 1);

    // One asset, again: the list of five minutes ago is used.
    let id = c.id_of("pdf").await;
    let report = c.check(&j!({"assetIds": [id]})).await;
    assert_eq!(report["available"], 1, "{report}");
    assert_eq!(s.gh.seen().len(), 1, "{:?}", s.gh.seen());

    // The plan: the old list by its sha and the files that change.
    let plan = c.plan("pdf").await;
    assert_eq!(plan["kind"], "update", "{plan}");
    assert_eq!(plan["title"]["en"], "Update “pdf”");
    assert_eq!(plan["title"]["ja"], "「pdf」を更新する");
    let u = &plan["update"];
    assert_eq!(u["method"], "skillLock", "{plan}");
    assert_eq!(u["undo"], "full");
    assert_eq!(u["from"], gitobj::short(&s.old_sha("pdf")));
    assert_eq!(u["to"], gitobj::short(&s.new_sha("pdf")));
    assert_eq!(u["folder"]["added"], 1, "{plan}");
    assert_eq!(u["folder"]["modified"], 2, "{plan}");
    assert_eq!(u["folder"]["removed"], 1, "{plan}");
    assert_eq!(plan["files"][0]["path"], "~/.agents/.skill-lock.json");
    assert!(s.gh.asked(&tree_path(SLUG, &s.old_sha("pdf"))) == 1);
    assert!(s.gh.asked(&format!("/{SLUG}/{NEW}/skills/pdf/")) >= 3);
    // Nothing written yet.
    assert_eq!(tree_of(&s.skill_dir("pdf")), files_before);
    assert_eq!(std::fs::read(s.paths.skill_lock()).unwrap(), lock_before);

    // Applied: the folder is the new version, the lock has the three values.
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(done["outcome"]["kind"], "updated", "{done}");
    assert_eq!(done["outcome"]["from"], u["from"]);
    assert_eq!(done["outcome"]["to"], u["to"]);
    assert!(
        done["backupDir"]
            .as_str()
            .unwrap()
            .starts_with("~/.acm/backups/")
    );
    let files = tree_of(&s.skill_dir("pdf"));
    assert_eq!(files["SKILL.md"], skill_md("pdf", "v2").as_bytes());
    assert_eq!(files["scripts/run.py"], b"print(2)\n");
    assert_eq!(files["deep/new.md"], b"new\n");
    assert!(!files.contains_key("gone.md"));
    let lock = s.lock();
    let original: Value = serde_json::from_slice(&lock_before).unwrap();
    assert_eq!(lock["skills"]["pdf"]["skillFolderHash"], s.new_sha("pdf"));
    assert!(lock["skills"]["pdf"].get("commit").is_none(), "{lock}");
    assert_ne!(
        lock["skills"]["pdf"]["updatedAt"],
        original["skills"]["pdf"]["updatedAt"]
    );
    assert_eq!(lock["skills"]["docx"], original["skills"]["docx"]);
    assert_eq!(lock["dismissed"], original["dismissed"]);
    let pdf = c.skill("pdf").await;
    assert_eq!(pdf["update"], "latest", "{pdf}");

    // The backup says it is an update, and can be restored.
    let backups = c.backups().await;
    let b = &backups[0];
    assert_eq!(b["id"], done["backupId"]);
    assert_eq!(b["kind"], "update", "{b}");
    assert_eq!(b["restorable"], true, "{b}");
    assert!(b.get("reason").is_none(), "{b}");
    assert_eq!(b["title"]["en"], "Update “pdf”");
    // The manifest itself says `toggle` (older versions of acm read it).
    let m: Value = serde_json::from_slice(
        &std::fs::read(
            s.paths
                .backups_dir()
                .join(b["id"].as_str().unwrap())
                .join("manifest.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(m["kind"], "toggle");
    assert_eq!(m["subject"]["type"], "update");

    let res = c
        .post_empty(&format!(
            "/api/backups/{}/restore-plan",
            b["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let restore = json(&res);
    assert_eq!(restore["kind"], "restore", "{restore}");
    assert_eq!(restore["title"]["en"], "Restore from backup: Update “pdf”");
    let res = c.apply(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    // Byte for byte (the folder the update added stays, empty).
    assert_eq!(tree_of(&s.skill_dir("pdf")), files_before);
    assert_eq!(three(&s.lock(), "pdf"), three(&original, "pdf"));
    assert_eq!(std::fs::read(s.paths.skill_lock()).unwrap(), lock_before);
    // The stored check says the newer version is still there.
    let pdf = c.skill("pdf").await;
    assert_eq!(pdf["update"], "available", "{pdf}");
}

// ---- without the network, at the rate limit -------------------------------------------

/// Without the network (`Policy::deny_all`), the lock-file skills cannot be
/// checked (`fetch_failed`, as the list tells), and the plugins are still
/// compared with their local copies.
#[tokio::test]
async fn without_the_network_the_lock_skills_fail_and_the_plugins_are_compared() {
    let fx = fixture::build();
    let srv = common::start_with_home(LONG, fx.paths.clone()).await;
    let c = Client::new(&srv).await;
    let report = c.check(&j!({})).await;
    assert!(report["failed"].as_u64().unwrap() >= 2, "{report}");
    let list = c.assets().await;
    let linked = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "linked-skill")
        .unwrap();
    assert_eq!(linked["update"], "unchecked", "{linked}");
    assert_eq!(
        linked["updateInfo"]["problem"]["en"], "Could not connect to GitHub",
        "{linked}"
    );
    let failed = list["updates"]["failed"].as_array().unwrap();
    assert!(
        failed.iter().any(|f| f["name"] == "linked-skill"),
        "{failed:?}"
    );
    // The plugins were compared (no network): their records are there.
    let store: Value =
        serde_json::from_slice(&std::fs::read(fx.paths.updates_state()).unwrap()).unwrap();
    assert!(
        store["plugins"].as_object().is_some_and(|p| !p.is_empty()),
        "{store}"
    );
    assert_eq!(
        store["lock"]["owner/repo@main"]["error"], "fetch_failed",
        "{store}"
    );
    // A plan cannot reach GitHub either.
    let id = linked["id"].as_str().unwrap();
    let res = c.post("/api/update-plans", &j!({"assetId": id})).await;
    assert_eq!(res.status, 502, "{}", res.text());
    assert_eq!(json(&res)["error"], "fetch_failed");
}

/// GitHub's rate limit: the check records until when acm does not ask, the
/// next check and the plan ask nothing before that time, and the plan says
/// so with the time apart (`retryAt`, 429).
#[tokio::test]
async fn the_rate_limit_stops_the_asking() {
    let s = scenario().await;
    let reset = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    s.gh.set(
        &tree_path(SLUG, "HEAD"),
        Answer::status(403)
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", reset.to_string()),
    );
    let (_srv, c) = serve(&s).await;
    let report = c.check(&j!({})).await;
    assert_eq!(report["github"]["remaining"], 0, "{report}");
    assert!(report["github"]["resetAt"].is_string(), "{report}");
    assert_eq!(report["failed"], 3, "{report}");
    let list = c.assets().await;
    assert!(list["updates"]["rateLimitedUntil"].is_string(), "{list}");
    assert_eq!(s.gh.seen().len(), 1);

    let again = c.check(&j!({})).await;
    assert_eq!(again["failed"], 3, "{again}");
    let res = c.plan_of("pdf").await;
    assert_eq!(res.status, 429, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "rate_limited");
    assert!(v["retryAt"].as_str().unwrap().ends_with('Z'), "{v}");
    assert_eq!(
        s.gh.seen().len(),
        1,
        "asked during the limit: {:?}",
        s.gh.seen()
    );
}

/// A switched-off skill's newer version is not counted in the report, as
/// the list does not count it (U-1); its own state still says so.
#[tokio::test]
async fn a_switched_off_skill_is_not_counted_as_outdated() {
    let s = scenario().await;
    // Copilot reads `~/.agents/skills` and has `xlsx` switched off.
    let settings = s.paths.copilot_dir().join("settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"disabledSkills":["xlsx"]}"#).unwrap();
    let (_srv, c) = serve(&s).await;
    assert_eq!(c.skill("xlsx").await["enabled"], false);
    let report = c.check(&j!({"assetIds": [c.id_of("xlsx").await]})).await;
    assert_eq!(report["available"], 0, "{report}");
    assert_eq!(c.skill("xlsx").await["update"], "available");
    // A check of one asset is not the time of the checks as a whole (U-2).
    assert!(c.assets().await["updates"]["checkedAt"].is_null());
    let report = c.check(&j!({})).await;
    assert_eq!(report["available"], 2, "{report}");
    assert_eq!(
        c.assets().await["updates"]["checkedAt"],
        report["checkedAt"]
    );
}

/// An answer that leaves 10 requests or fewer is told in the report, with
/// when the limit is reset (C-4); more than that is not.
#[tokio::test]
async fn few_requests_left_are_told() {
    let reset = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    for (left, told) in [("3", true), ("50", false)] {
        let s = scenario().await;
        s.gh.set(
            &tree_path(SLUG, "HEAD"),
            Answer::ok(s.new.head_json(NEW))
                .tagged(&format!("\"{NEW}\""))
                .header("x-ratelimit-remaining", left)
                .header("x-ratelimit-reset", reset.to_string()),
        );
        let (_srv, c) = serve(&s).await;
        let report = c.check(&j!({})).await;
        assert_eq!(report["available"], 3, "{report}");
        if told {
            assert_eq!(report["github"]["remaining"], 3, "{report}");
            let at = report["github"]["resetAt"].as_str().unwrap();
            assert!(at.ends_with('Z'), "{report}");
        } else {
            assert!(report.get("github").is_none(), "{report}");
        }
        // Not a limit: nothing waits for the reset.
        assert!(c.assets().await["updates"]["rateLimitedUntil"].is_null());
    }
}

// ---- one at a time, stopping, hanging up ------------------------------------------------

/// A second repository whose list comes after `delay`: the skill `slow`.
fn add_slow(s: &Scenario, delay: Duration) {
    let repo = Repo::default().with("skills/slow/SKILL.md", &skill_md("slow", "v1"));
    let newer = Repo::default().with("skills/slow/SKILL.md", &skill_md("slow", "v2"));
    install(&s.paths, "slow", &repo, "skills/slow");
    s.gh.set(
        &tree_path("a/slow", "HEAD"),
        Answer::ok(newer.head_json(NEW)).after(delay),
    );
    let mut lock = s.lock();
    lock["skills"]["slow"] = lock_entry("a/slow", "skills/slow", &repo.folder_sha("skills/slow"));
    std::fs::write(
        s.paths.skill_lock(),
        serde_json::to_string_pretty(&lock).unwrap(),
    )
    .unwrap();
}

async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The servers of these tests share one process, so one application at a
/// time among all of them (`engine::apply`). A test that times an
/// application holds this alone (`write`); the tests whose applications
/// run a program for a while (git, the stand-in CLIs) hold it together
/// (`read`), so that none of theirs holds the timed one up.
static TIMED: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// A check can be stopped between two reads: what is left is not asked.
#[tokio::test]
async fn a_check_can_be_stopped() {
    let s = scenario().await;
    add_slow(&s, Duration::from_secs(2));
    let (_srv, c) = serve(&s).await;
    let res = c.post_empty("/api/updates/cancel").await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res), j!({"ok": true, "running": false}));

    let c2 = Client {
        port: c.port,
        cookie: c.cookie.clone(),
    };
    let check = tokio::spawn(async move { c2.check(&j!({})).await });
    wait_until("the slow list", || s.gh.asked("/repos/a/slow/") == 1).await;
    let res = c.post_empty("/api/updates/cancel").await;
    assert_eq!(json(&res), j!({"ok": true, "running": true}));
    let report = check.await.unwrap();
    assert_eq!(report["cancelled"], true, "{report}");
    // `a/slow` comes first; `o/r` was never asked.
    assert_eq!(s.gh.asked("/repos/o/r/"), 0, "{:?}", s.gh.seen());
    let res = c.post_empty("/api/updates/cancel").await;
    assert_eq!(json(&res)["running"], false);
    // What it found is kept, but a stopped check is not a check of
    // everything (U-2).
    let store = s.store().unwrap();
    assert!(store["lock"]["a/slow@HEAD"].is_object(), "{store}");
    assert!(store.get("lastFullCheck").is_none(), "{store}");
    assert!(c.assets().await["updates"]["checkedAt"].is_null());
}

/// `updates.json` has one writer at a time: an update applied while a
/// check runs answers without waiting for the check, and its record waits
/// for the end of the check instead of being written over by it.
#[tokio::test]
async fn the_record_of_an_update_waits_for_the_check() {
    let _alone = TIMED.write().await;
    let s = scenario().await;
    add_slow(&s, Duration::from_secs(4));
    let (_srv, c) = serve(&s).await;
    let plan = c.plan("pdf").await;
    assert!(s.store().is_none());

    let slow = c.id_of("slow").await;
    let c2 = Client {
        port: c.port,
        cookie: c.cookie.clone(),
    };
    let check = tokio::spawn(async move { c2.check(&j!({"assetIds": [slow]})).await });
    wait_until("the slow list", || s.gh.asked("/repos/a/slow/") == 1).await;
    let started = Instant::now();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    // The check holds the lock: nothing recorded yet.
    assert!(
        s.store().is_none(),
        "recorded during the check: {:?}",
        s.store()
    );
    let report = check.await.unwrap();
    assert_eq!(report["available"], 1, "{report}");
    // Both: the check's record, and the update's after it.
    wait_until("the record of the update", || {
        s.store()
            .is_some_and(|v| v["lock"]["o/r@HEAD"]["folders"]["skills/pdf"] == s.new_sha("pdf"))
    })
    .await;
    let store = s.store().unwrap();
    assert!(store["lock"]["a/slow@HEAD"].is_object(), "{store}");
    assert_eq!(c.skill("pdf").await["update"], "latest");
}

/// A check and an update whose client hangs up run to their end (the lock
/// stays held until they are over, and what they write is complete).
#[tokio::test]
async fn a_client_that_hangs_up_does_not_cut_a_check_or_an_update_short() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let s = scenario().await;
    add_slow(&s, Duration::from_secs(1));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let first = AtomicBool::new(true);
    let hooks = Hooks {
        before_put: Some(Box::new(move |_: &Path| {
            if first.swap(false, Ordering::SeqCst) {
                let _ = started_tx.send(());
                let _ = release_rx
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10));
            }
        })),
        ..Hooks::default()
    };
    let (_srv, c) = serve_with(
        &s,
        server::Options {
            hooks,
            ..server::Options::default()
        },
    )
    .await;

    // The check: asked, then the client goes.
    let mut sock = raw_post(&c, "/api/updates/check", b"{}").await;
    wait_until("the check", || s.gh.asked("/repos/a/slow/") == 1).await;
    sock.shutdown().await.unwrap();
    drop(sock);
    wait_until("the check's record", || {
        s.store()
            .is_some_and(|v| v["lock"]["a/slow@HEAD"].is_object())
    })
    .await;

    // The update: the write starts, the client goes, the write ends.
    let plan = c.plan("pdf").await;
    let body = serde_json::to_vec(&j!({"digest": plan["digest"]})).unwrap();
    let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    let mut sock = raw_post(&c, &path, &body).await;
    tokio::task::spawn_blocking(move || started_rx.recv_timeout(Duration::from_secs(10)))
        .await
        .unwrap()
        .expect("the write starts");
    sock.shutdown().await.unwrap();
    drop(sock);
    tokio::time::sleep(Duration::from_millis(100)).await;
    release_tx.send(()).unwrap();
    let lock = s.paths.skill_lock();
    let want = s.new_sha("pdf");
    wait_until("the update", || {
        std::fs::read(&lock).ok().is_some_and(|b| {
            serde_json::from_slice::<Value>(&b)
                .is_ok_and(|v| v["skills"]["pdf"]["skillFolderHash"] == want)
        })
    })
    .await;
    assert_eq!(
        tree_of(&s.skill_dir("pdf"))["SKILL.md"],
        skill_md("pdf", "v2").as_bytes()
    );
}

/// Sends a POST and leaves without reading the answer.
async fn raw_post(c: &Client, path: &str, body: &[u8]) -> tokio::net::TcpStream {
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n\r\n",
        port = c.port,
        cookie = c.cookie,
        len = body.len(),
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    let mut s = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, c.port))
        .await
        .unwrap();
    s.write_all(&out).await.unwrap();
    s
}

// ---- the plans held ------------------------------------------------------------------------

/// Two plans of updates at most, the restores of updates among them; the
/// oldest goes first. They expire like any plan.
#[tokio::test]
async fn update_plans_are_capped_and_the_restores_of_updates_count() {
    let s = scenario().await;
    let (_srv, c) = serve(&s).await;
    let p1 = c.plan("pdf").await;
    let p2 = c.plan("docx").await;
    let p3 = c.plan("xlsx").await;
    let res = c.apply(&p1).await;
    assert_eq!(res.status, 404, "{}", res.text());
    assert_eq!(json(&res)["error"], "plan_not_found");
    let res = c.apply(&p3).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let b3 = json(&res)["backupId"].as_str().unwrap().to_string();
    // Held: p2. Then p4 and the restore of p3's update: p2 goes.
    let p4 = c.plan("pdf").await;
    let res = c
        .post_empty(&format!("/api/backups/{b3}/restore-plan"))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let r = json(&res);
    let res = c.apply(&p2).await;
    assert_eq!(res.status, 404, "{}", res.text());
    let res = c.apply(&p4).await;
    assert_eq!(res.status, 200, "{}", res.text());
    // The restore is still held: the lock file changed since (p4), so it
    // is stale, not gone.
    let res = c.apply(&r).await;
    assert_eq!(res.status, 409, "{}", res.text());
    assert_eq!(json(&res)["error"], "stale");
    let res = c
        .post_empty(&format!("/api/backups/{b3}/restore-plan"))
        .await;
    let res = c.apply(&json(&res)).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(
        tree_of(&s.skill_dir("xlsx"))["SKILL.md"],
        skill_md("xlsx", "v1").as_bytes()
    );
}

/// A plan of an update that is refused, or a restore with nothing to put
/// back, drops none of the two plans held: room is made only when the new
/// plan starts to hold files (W-1).
#[tokio::test]
async fn a_plan_that_fails_drops_no_held_plan() {
    let s = scenario().await;
    let (_srv, c) = serve(&s).await;
    // A backup whose restore finds nothing to do: updated, then restored.
    let p = c.plan("pdf").await;
    let res = c.apply(&p).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let b = json(&res)["backupId"].as_str().unwrap().to_string();
    let res = c
        .post_empty(&format!("/api/backups/{b}/restore-plan"))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let res = c.apply(&json(&res)).await;
    assert_eq!(res.status, 200, "{}", res.text());

    let held = [c.plan("pdf").await, c.plan("docx").await];
    // An asset that is not there, and a restore with nothing to put back.
    let res = c
        .post("/api/update-plans", &j!({"assetId": "0123456789abcdef"}))
        .await;
    assert_ne!(res.status, 200, "{}", res.text());
    let res = c
        .post_empty(&format!("/api/backups/{b}/restore-plan"))
        .await;
    assert_ne!(res.status, 200, "{}", res.text());
    assert!(
        json(&res)["message"]["en"]
            .as_str()
            .is_some_and(|m| m.contains("nothing to restore")),
        "{}",
        res.text()
    );
    // Both are still held: the first applies, the second is stale (the
    // lock file changed), not gone.
    let res = c.apply(&held[0]).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let res = c.apply(&held[1]).await;
    assert_eq!(res.status, 409, "{}", res.text());
    assert_eq!(json(&res)["error"], "stale");
}

#[tokio::test]
async fn update_plans_expire() {
    let s = scenario().await;
    let (_srv, c) = serve_with(
        &s,
        server::Options {
            plan_ttl: Duration::from_millis(800),
            ..server::Options::default()
        },
    )
    .await;
    let plan = c.plan("pdf").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 404, "{}", res.text());
    assert_eq!(json(&res)["error"], "plan_not_found");
    assert_eq!(
        tree_of(&s.skill_dir("pdf"))["SKILL.md"],
        skill_md("pdf", "v1").as_bytes()
    );
}

// ---- refusals ------------------------------------------------------------------------------

/// A backup of an update by hand: `method`, written by `program`.
fn update_manifest(paths: &Paths, id: &str, subject: UpdateSubject, program: Option<&str>) {
    let m = Manifest {
        version: 1,
        id: id.into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        kind: PlanKind::Toggle,
        title: format!("「{}」を更新する", subject.asset_name),
        subject: Some(Subject::Update(subject)),
        asset_id: None,
        status: "applied".into(),
        entries: Vec::new(),
        commands: program.into_iter().map(str::to_string).collect(),
        kept: Vec::new(),
    };
    let dir = paths.backups_dir().join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&m).unwrap(),
    )
    .unwrap();
}

fn subject(name: &str, method: acm_core::model::UpdateMethod) -> UpdateSubject {
    UpdateSubject {
        asset_name: name.into(),
        method,
        from: "1.0.0".into(),
        to: "1.1.0".into(),
        origin: format!("{name}@market"),
        lock: None,
        git: None,
        created_dirs: Vec::new(),
        dir_roots: Vec::new(),
        assets: Vec::new(),
    }
}

/// Bad bodies, unknown assets, assets acm does not update, and the backups
/// acm cannot restore.
#[tokio::test]
async fn refusals_say_why() {
    use acm_core::model::UpdateMethod;
    let s = scenario().await;
    // A skill without a source.
    common::install(
        &s.paths,
        "manual",
        &Repo::default().with("x/SKILL.md", &skill_md("manual", "v1")),
        "x",
    );
    update_manifest(
        &s.paths,
        "20260101-000000-00000a",
        subject("demo", UpdateMethod::ClaudePlugin),
        Some("claude"),
    );
    let mut git = subject("tools", UpdateMethod::Git);
    git.git = Some(GitUndo {
        toplevel: s.paths.home().join("repos/tools"),
        git_dir: s.paths.home().join("repos/tools/.git"),
        branch: "main".into(),
        remote: "origin".into(),
        host: "example.com".into(),
        from: OLD.into(),
        to: NEW.into(),
    });
    update_manifest(&s.paths, "20260101-000000-00000b", git, Some("git"));
    let (_srv, c) = serve(&s).await;

    for body in [
        &b"[1]"[..],
        br#"{"assetIds": ["../x"]}"#,
        br#"{"assetIds": 3}"#,
    ] {
        let res = c.post_bytes("/api/updates/check", body.to_vec()).await;
        assert_eq!(res.status, 422, "{}", res.text());
        assert_eq!(json(&res)["error"], "bad_request");
    }
    // An empty body checks everything.
    let res = c.post_bytes("/api/updates/check", Vec::new()).await;
    assert_eq!(res.status, 200, "{}", res.text());

    let res = c.post("/api/update-plans", &j!({})).await;
    assert_eq!(res.status, 422, "{}", res.text());
    for id in ["../x", "0123456789abcdef"] {
        let res = c.post("/api/update-plans", &j!({"assetId": id})).await;
        assert_eq!(res.status, 404, "{id}: {}", res.text());
        assert_eq!(json(&res)["error"], "not_found");
    }
    let res = c.plan_of("manual").await;
    assert_eq!(res.status, 422, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "not_updatable");
    assert_eq!(
        v["message"]["en"],
        "acm cannot update it because its update source is unknown."
    );

    // The backups: a CLI's update cannot be restored, and says why.
    let backups = c.backups().await;
    let cli = backups
        .iter()
        .find(|b| b["id"] == "20260101-000000-00000a")
        .unwrap();
    assert_eq!(cli["kind"], "update", "{cli}");
    assert_eq!(cli["restorable"], false, "{cli}");
    assert!(
        cli["reason"]["en"]
            .as_str()
            .unwrap()
            .starts_with("acm cannot restore an update made by the official CLI"),
        "{cli}"
    );
    let res = c
        .post_empty("/api/backups/20260101-000000-00000a/restore-plan")
        .await;
    assert_eq!(res.status, 422, "{}", res.text());
    assert_eq!(json(&res)["error"], "not_restorable");
    // A git update's undo needs its working tree, which is not there.
    let res = c
        .post_empty("/api/backups/20260101-000000-00000b/restore-plan")
        .await;
    assert_eq!(res.status, 422, "{}", res.text());
    assert_eq!(json(&res)["error"], "unsupported");
}

// ---- git working trees (P5c) ---------------------------------------------------------------

/// A server on the fake home of `g` (the marketplace and GitHub reach no
/// host; git asks the bare remotes of that home).
async fn serve_git(g: &GitHome) -> (RunningServer, Client) {
    let srv = common::start_with_home(LONG, g.paths.clone()).await;
    let c = Client::new(&srv).await;
    (srv, c)
}

impl Client {
    async fn restore_plan(&self, backup: &Value) -> Response {
        let id = backup.as_str().unwrap_or_else(|| panic!("{backup}"));
        self.post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await
    }

    /// Waits until the listed skill `name` is in `state`: an applied
    /// update's record may follow its answer.
    async fn until_state(&self, name: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let s = self.skill(name).await;
            if s["update"] == state {
                return s;
            }
            assert!(Instant::now() < deadline, "{name} is not {state}: {s}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// The error of `res`, which must have `status` and `code`.
fn refused(res: &Response, status: u16, code: &str) -> Value {
    assert_eq!(res.status, status, "{code}: {}", res.text());
    let v = json(res);
    assert_eq!(v["error"], code, "{v}");
    v
}

/// The last `n` arguments of the plan's git command.
fn last_args(plan: &Value, n: usize) -> Vec<String> {
    let args = plan["commands"][0]["args"].as_array().unwrap();
    args[args.len() - n..]
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect()
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

/// The whole way of a skill in a git working tree reached through a
/// junction: the list starts no git; a check writes nothing in `.git` and
/// marks both skills of the tree; the plan fetches objects only; the
/// fast-forward moves `HEAD`, copies no file and is recorded; the backup
/// is undone with `reset --keep`, and the undo's backup puts the update
/// back.
#[tokio::test]
async fn a_git_skill_is_checked_updated_and_undone() {
    let _programs = TIMED.read().await;
    let Some(g) = GitHome::new("update_api-") else {
        return;
    };
    let r = g.repos();
    let from = g.head(&r.work);
    let dot_git = r.work.join(".git");
    let (_srv, c) = serve_git(&g).await;

    // The list: the method, without starting git (nothing in `.git`
    // changes, not even the index).
    let before = listing(&dot_git);
    let a = c.skill("a").await;
    assert_eq!(a["update"], "unchecked", "{a}");
    let info = &a["updateInfo"];
    assert_eq!(info["method"], "git", "{a}");
    assert_eq!(info["canCheck"], true, "{a}");
    assert_eq!(info["canApply"], true, "{a}");
    assert_eq!(info["current"], short(&from), "{a}");
    // Up to date, by a check of the one asset.
    let report = c.check(&j!({"assetIds": [a["id"]]})).await;
    assert_eq!(report["latest"], 1, "{report}");
    assert_eq!(report["available"], 0, "{report}");
    assert_eq!(c.skill("a").await["update"], "latest");
    assert_eq!(listing(&dot_git), before, "a check wrote in .git");

    // New commits: both skills of the tree are outdated.
    g.commit(&r.other, "skills/a/SKILL.md", &skill_md("a", "v2"));
    let to = g.upstream(&r, "skills/a/more.md", "more\n");
    let report = c.check(&j!({})).await;
    assert_eq!(report["available"], 2, "{report}");
    assert_eq!(report["failed"], 0, "{report}");
    for name in ["a", "b"] {
        let s = c.skill(name).await;
        assert_eq!(s["update"], "available", "{s}");
        assert_eq!(s["updateInfo"]["latest"], short(&to), "{s}");
    }
    assert_eq!(listing(&dot_git), before, "a check wrote in .git");

    // The plan: the new commits' objects only (no ref, no FETCH_HEAD),
    // `HEAD` and the files as they were.
    let refs = without_objects(&dot_git);
    let plan = c.plan("a").await;
    assert_eq!(
        without_objects(&dot_git),
        refs,
        "the plan wrote more than objects"
    );
    assert!(
        listing(&dot_git).len() > before.len(),
        "no object was fetched"
    );
    assert!(!dot_git.join("FETCH_HEAD").exists());
    assert_eq!(g.head(&r.work), from);
    assert!(!r.work.join("skills/a/more.md").exists());
    assert_eq!(plan["kind"], "update", "{plan}");
    assert_eq!(plan["title"]["en"], "Update the repository of “a” with git");
    assert_eq!(plan["title"]["ja"], "「a」のリポジトリを git で更新する");
    let u = &plan["update"];
    assert_eq!(u["method"], "git", "{plan}");
    assert_eq!(u["undo"], "git", "{plan}");
    assert_eq!(u["from"], short(&from));
    assert_eq!(u["to"], short(&to));
    assert_eq!(u["commits"]["count"], 2, "{plan}");
    assert_eq!(u["git"]["toplevel"], "~/src/work", "{plan}");
    assert_eq!(u["git"]["branch"], "main", "{plan}");
    assert_eq!(u["folder"]["added"], 1, "{plan}");
    assert_eq!(u["folder"]["modified"], 1, "{plan}");
    // b's files do not change: no other asset is reached.
    assert!(u.get("affectedAssets").is_none(), "{plan}");
    // A remote on this PC: git asks no host.
    assert_eq!(u["network"], j!([]), "{plan}");
    assert!(plan["files"].as_array().unwrap().is_empty(), "{plan}");
    let cmd = &plan["commands"][0];
    assert_eq!(cmd["program"], "git", "{plan}");
    assert_eq!(cmd["cwd"], "~/src/work", "{plan}");
    assert_eq!(
        last_args(&plan, 6),
        [
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-edit",
            "--no-stat",
            to.as_str()
        ]
    );
    let text = plan.to_string();
    assert!(!text.contains("update_api-"), "a full path: {text}");

    // Applied: `HEAD` moves, the list says up to date (the record).
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(
        done["outcome"],
        j!({"kind": "updated", "from": short(&from), "to": short(&to)}),
        "{done}"
    );
    assert!(
        done["backupDir"]
            .as_str()
            .unwrap()
            .starts_with("~/.acm/backups/"),
        "{done}"
    );
    assert_eq!(g.head(&r.work), to);
    assert_eq!(read(&r.work.join("skills/a/SKILL.md")), skill_md("a", "v2"));
    for name in ["a", "b"] {
        c.until_state(name, "latest").await;
    }
    let store: Value =
        serde_json::from_slice(&std::fs::read(g.paths.updates_state()).unwrap()).unwrap();
    let records = store["git"].as_object().unwrap();
    assert_eq!(records.len(), 1, "{store}");
    let rec = records.values().next().unwrap();
    assert_eq!(rec["head"], to.as_str(), "{store}");

    // The backup copies no file; it can be undone.
    let backups = c.backups().await;
    let b = &backups[0];
    assert_eq!(b["id"], done["backupId"]);
    assert_eq!(b["kind"], "update", "{b}");
    assert_eq!(b["restorable"], true, "{b}");
    assert_eq!(b["title"]["en"], "Update the repository of “a” with git");
    assert_eq!(b["files"], j!([]), "{b}");
    // Where the update moved `HEAD` instead (the screen's row of the record).
    // Restoring it is the undo (`reset --keep`).
    assert_eq!(
        b["git"],
        j!({"toplevel": "~/src/work", "branch": "main", "from": short(&from), "to": short(&to), "restoreBy": "reset"}),
        "{b}"
    );
    let names: Vec<String> = std::fs::read_dir(
        g.paths
            .backups_dir()
            .join(done["backupId"].as_str().unwrap()),
    )
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .collect();
    assert_eq!(names, ["manifest.json"]);

    // The undo: `reset --keep` back to where it was.
    let res = c.restore_plan(&b["id"]).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let undo = json(&res);
    assert_eq!(undo["kind"], "restore", "{undo}");
    assert_eq!(undo["title"]["en"], "Undo the git update of “a”");
    assert_eq!(undo["title"]["ja"], "「a」の git の更新を取り消す");
    assert_eq!(last_args(&undo, 3), ["reset", "--keep", from.as_str()]);
    assert_eq!(undo["commands"][0]["cwd"], "~/src/work", "{undo}");
    let notes = undo["notes"].to_string();
    assert!(
        notes.contains("git rewrites the working tree that the links point into (~/src/work)"),
        "{notes}"
    );
    let res = c.apply(&undo).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let undone = json(&res);
    assert_eq!(
        undone["outcome"],
        j!({"kind": "updated", "from": short(&to), "to": short(&from)}),
        "{undone}"
    );
    assert_eq!(g.head(&r.work), from);
    assert!(!r.work.join("skills/a/more.md").exists());
    assert_eq!(read(&r.work.join("skills/a/SKILL.md")), skill_md("a", "v1"));
    // The record is about the commit of the update: not this one.
    assert_eq!(c.skill("a").await["update"], "unchecked");

    // The undo's backup puts the update back: the same fast-forward.
    let backups = c.backups().await;
    let b2 = &backups[0];
    assert_eq!(b2["id"], undone["backupId"]);
    assert_eq!(b2["kind"], "restore", "{b2}");
    assert_eq!(b2["restorable"], true, "{b2}");
    assert_eq!(b2["title"]["en"], "Undo the git update of “a”");
    // The undo moved it back.
    assert_eq!(b2["git"]["from"], short(&to), "{b2}");
    assert_eq!(b2["git"]["to"], short(&from), "{b2}");
    // Restoring it is the fast-forward again; the update's own, the undo.
    assert_eq!(b2["git"]["restoreBy"], "merge", "{b2}");
    assert_eq!(backups[1]["git"]["restoreBy"], "reset", "{backups:?}");
    let res = c.restore_plan(&b2["id"]).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let redo = json(&res);
    assert_eq!(
        redo["title"]["en"],
        "Restore from backup (×2): Update the repository of “a” with git"
    );
    assert_eq!(last_args(&redo, 2), ["--no-stat", to.as_str()]);
    let res = c.apply(&redo).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(g.head(&r.work), to);
    // Put back already: nothing to restore.
    let v = refused(&c.restore_plan(&b2["id"]).await, 422, "unsupported");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("nothing to restore"),
        "{v}"
    );
}

/// What stops a git update, over HTTP, with its code and status: nothing
/// new, uncommitted changes (named apart), another git running, histories
/// that diverged (422); a change after the plan (409 `stale`, nothing run,
/// no backup); a file that is not tracked where git puts one (502
/// `cli_failed` with the backup and git's words, nothing changed); and what
/// stops its undo (uncommitted changes in the files it changes, commits
/// after the update).
#[tokio::test]
async fn git_refusals_and_failures_have_their_codes() {
    let _programs = TIMED.read().await;
    let Some(g) = GitHome::new("update_api-") else {
        return;
    };
    let r = g.repos();
    let from = g.head(&r.work);
    let (_srv, c) = serve_git(&g).await;

    let v = refused(&c.plan_of("a").await, 422, "not_updatable");
    assert_eq!(v["message"]["en"], "It is already up to date.");
    let to = g.upstream(&r, "skills/a/more.md", "theirs\n");

    std::fs::write(r.work.join("skills/b/SKILL.md"), "changed").unwrap();
    let v = refused(&c.plan_of("a").await, 422, "git_dirty");
    assert_eq!(v["paths"], j!(["skills/b/SKILL.md"]), "{v}");
    // A check stores it (the list says why acm does not update it); the
    // plan reads the tree again and says the same, with the files.
    c.check(&j!({})).await;
    let a = c.skill("a").await;
    assert_eq!(a["update"], "available", "{a}");
    assert_eq!(a["updateInfo"]["canApply"], false, "{a}");
    assert!(
        a["updateInfo"]["reason"]["en"]
            .as_str()
            .unwrap()
            .contains("uncommitted changes"),
        "{a}"
    );
    let v = refused(&c.plan_of("a").await, 422, "git_dirty");
    assert_eq!(v["paths"], j!(["skills/b/SKILL.md"]), "{v}");
    g.git(&r.work, &["checkout", "-q", "--", "skills/b/SKILL.md"]);
    // Clean again: the stored check is out of date, the plan is not.
    assert_eq!(c.skill("a").await["updateInfo"]["canApply"], false);
    let res = c.plan_of("a").await;
    assert_eq!(res.status, 200, "{}", res.text());

    let lock = r.work.join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();
    refused(&c.plan_of("a").await, 422, "git_locked");
    std::fs::remove_file(&lock).unwrap();

    g.commit(&r.work, "skills/a/local.md", "mine\n");
    let v = refused(&c.plan_of("a").await, 422, "git_diverged");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("cannot fast-forward"),
        "{v}"
    );
    g.git(&r.work, &["reset", "-q", "--hard", &from]);

    // After the plan, a change to a tracked file: nothing runs, no backup,
    // and the plan is used.
    let plan = c.plan("a").await;
    std::fs::write(r.work.join("skills/a/SKILL.md"), "changed").unwrap();
    let v = refused(&c.apply(&plan).await, 409, "stale");
    assert!(
        v["message"]["en"].as_str().unwrap().contains("~/src/work"),
        "{v}"
    );
    assert!(c.backups().await.is_empty());
    g.git(&r.work, &["checkout", "-q", "--", "skills/a/SKILL.md"]);
    refused(&c.apply(&plan).await, 404, "plan_not_found");
    // Another git running.
    let plan = c.plan("a").await;
    std::fs::write(&lock, "").unwrap();
    refused(&c.apply(&plan).await, 422, "git_locked");
    std::fs::remove_file(&lock).unwrap();
    assert!(c.backups().await.is_empty());

    // An ignored file where the update adds one: the confirmation names
    // it, and git stops before it changes anything.
    std::fs::write(r.work.join(".git/info/exclude"), "more.md\n").unwrap();
    std::fs::write(r.work.join("skills/a/more.md"), "mine\n").unwrap();
    let plan = c.plan("a").await;
    let cautions = plan["update"]["cautions"].to_string();
    assert!(cautions.contains("skills/a/more.md"), "{cautions}");
    let v = refused(&c.apply(&plan).await, 502, "cli_failed");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("would overwrite files that are not tracked"),
        "{v}"
    );
    assert!(v["cliOutput"].as_str().unwrap().contains("more.md"), "{v}");
    assert!(
        v["backupDir"]
            .as_str()
            .unwrap()
            .starts_with("~/.acm/backups/"),
        "{v}"
    );
    assert_eq!(v["state"]["en"], "acm has not undone anything.", "{v}");
    assert_eq!(g.head(&r.work), from);
    assert_eq!(read(&r.work.join("skills/a/more.md")), "mine\n");
    std::fs::remove_file(r.work.join("skills/a/more.md")).unwrap();

    // Updated; what stops its undo.
    let plan = c.plan("a").await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let backup = json(&res)["backupId"].clone();
    assert_eq!(g.head(&r.work), to);
    std::fs::write(r.work.join("skills/a/more.md"), "edited\n").unwrap();
    let v = refused(&c.restore_plan(&backup).await, 422, "git_dirty");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("skills/a/more.md"),
        "{v}"
    );
    g.git(&r.work, &["checkout", "-q", "--", "skills/a/more.md"]);
    g.commit(&r.work, "skills/a/later.md", "later\n");
    let v = refused(&c.restore_plan(&backup).await, 422, "not_restorable");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("commits were added"),
        "{v}"
    );
    g.git(&r.work, &["reset", "-q", "--hard", &to]);
    let res = c.restore_plan(&backup).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let res = c.apply(&json(&res)).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(g.head(&r.work), from);
}

/// The plans of git updates (and the undo of one) count among the two plans
/// of updates held, the oldest going first; a plan made before another
/// moved `HEAD` is stale.
#[tokio::test]
async fn git_plans_count_among_the_held_update_plans() {
    let _programs = TIMED.read().await;
    let Some(g) = GitHome::new("update_api-") else {
        return;
    };
    let r = g.repos();
    let from = g.head(&r.work);
    let one = g.upstream(&r, "skills/a/one.md", "1\n");
    let (_srv, c) = serve_git(&g).await;
    let p1 = c.plan("a").await;
    let p2 = c.plan("b").await;
    let p3 = c.plan("a").await;
    refused(&c.apply(&p1).await, 404, "plan_not_found");
    let res = c.apply(&p3).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let b3 = json(&res)["backupId"].clone();
    assert_eq!(g.head(&r.work), one);
    refused(&c.apply(&p2).await, 409, "stale");

    // A new update and the undo of the last one are held; a third plan
    // sends the oldest away.
    g.upstream(&r, "skills/a/two.md", "2\n");
    let q1 = c.plan("a").await;
    let res = c.restore_plan(&b3).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let undo = json(&res);
    let q2 = c.plan("b").await;
    refused(&c.apply(&q1).await, 404, "plan_not_found");
    let res = c.apply(&undo).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(g.head(&r.work), from);
    refused(&c.apply(&q2).await, 409, "stale");
}

/// A filter command of shell builtins only (no program to find): it passes
/// the file on as it is, after a second or two.
const SLOW_FILTER: &str = "s=$SECONDS; while [ $((SECONDS - s)) -lt 2 ]; do :; done; \
     while IFS= read -r l || [ -n \"$l\" ]; do printf '%s\\n' \"$l\"; done";

/// A git update whose client hangs up while git checks the files out runs
/// to its end, and is recorded.
#[tokio::test]
async fn a_git_update_runs_to_its_end_when_the_client_hangs_up() {
    let _programs = TIMED.read().await;
    let Some(g) = GitHome::new("update_api-") else {
        return;
    };
    let r = g.repos();
    let to = g.upstream(&r, "skills/a/SKILL.md", &skill_md("a", "v2"));
    let (_srv, c) = serve_git(&g).await;
    let plan = c.plan("a").await;
    // After the plan: checking a Markdown file out takes a while.
    std::fs::write(r.work.join(".git/info/attributes"), "*.md filter=slow\n").unwrap();
    g.git(&r.work, &["config", "filter.slow.smudge", SLOW_FILTER]);

    let body = serde_json::to_vec(&j!({"digest": plan["digest"]})).unwrap();
    let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    let mut sock = raw_post(&c, &path, &body).await;
    // The backup is made right before git starts.
    let backups = g.paths.backups_dir();
    wait_until("the backup", || {
        std::fs::read_dir(&backups).is_ok_and(|mut d| d.next().is_some())
    })
    .await;
    sock.shutdown().await.unwrap();
    drop(sock);
    assert_ne!(
        g.head(&r.work),
        to,
        "the fast-forward ended before the client left"
    );
    wait_until("the fast-forward", || g.head(&r.work) == to).await;
    assert_eq!(read(&r.work.join("skills/a/SKILL.md")), skill_md("a", "v2"));
    c.until_state("a", "latest").await;
}

// ---- plugins by their official CLIs (P5d) ----------------------------------------------------

/// A server on the fake home of `h`: the stand-in CLIs on its CLI path,
/// and the marketplace and GitHub reaching no host.
async fn serve_plugins(h: &PluginHome) -> (RunningServer, Client) {
    let srv = common::start_with_home(LONG, h.paths.clone()).await;
    let c = Client::new(&srv).await;
    (srv, c)
}

impl Client {
    /// The user's plugin `name` that `harness` reads.
    async fn plugin(&self, name: &str, harness: &str) -> Value {
        self.assets().await["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| {
                a["kind"] == "plugin"
                    && a["name"] == name
                    && a["scope"] == "user"
                    && a["readers"]
                        .as_array()
                        .is_some_and(|r| r.iter().any(|r| r["harness"] == harness))
            })
            .unwrap_or_else(|| panic!("plugin {name} of {harness}"))
            .clone()
    }

    async fn plugin_plan_of(&self, name: &str, harness: &str) -> Response {
        let id = self.plugin(name, harness).await["id"].clone();
        self.post("/api/update-plans", &j!({"assetId": id})).await
    }

    async fn plugin_plan(&self, name: &str, harness: &str) -> Value {
        let res = self.plugin_plan_of(name, harness).await;
        assert_eq!(res.status, 200, "{name}: {}", res.text());
        json(&res)
    }

    /// Waits until the plugin is in `state` (the record of an applied
    /// update may follow its answer).
    async fn until_plugin_state(&self, name: &str, harness: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let p = self.plugin(name, harness).await;
            if p["update"] == state {
                return p;
            }
            assert!(Instant::now() < deadline, "{name} is not {state}: {p}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// The hosts of a plan's `update.network`.
fn hosts(plan: &Value) -> Vec<String> {
    plan["update"]["network"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["host"].as_str().unwrap().to_string())
        .collect()
}

/// The backup `id` as the list shows it.
async fn backup_of(c: &Client, id: &Value) -> Value {
    c.backups()
        .await
        .into_iter()
        .find(|b| b["id"] == *id)
        .unwrap_or_else(|| panic!("backup {id}"))
}

/// The whole way of a Claude Code plugin: the list and a check start no
/// CLI; the plan reads files only and says what the CLI is expected to
/// rewrite, what the new version brings and where the CLI connects; the
/// application runs `claude plugin update` in `~/.acm/run` without
/// telemetry, answers with the versions, and is recorded (the list says up
/// to date); the backup keeps the two files the CLI rewrote, for the
/// record, and is not restorable.
#[tokio::test]
async fn a_claude_code_plugin_is_updated_by_its_cli() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    let installed = std::fs::read(h.paths.claude_installed_plugins()).unwrap();
    let settings = std::fs::read(h.paths.claude_settings()).unwrap();
    let (_srv, c) = serve_plugins(&h).await;

    // The list: the method, without starting the CLI.
    let demo = c.plugin("demo", "claude").await;
    assert_eq!(demo["update"], "unchecked", "{demo}");
    let info = &demo["updateInfo"];
    assert_eq!(info["method"], "claudePlugin", "{demo}");
    assert_eq!(info["canCheck"], true, "{demo}");
    assert_eq!(info["canApply"], true, "{demo}");
    assert_eq!(info["current"], "1.0.0", "{demo}");
    // A check compares it with the local copy of the marketplace.
    let report = c.check(&j!({"assetIds": [demo["id"]]})).await;
    assert_eq!(report["available"], 1, "{report}");
    let demo = c.plugin("demo", "claude").await;
    assert_eq!(demo["update"], "available", "{demo}");
    assert_eq!(demo["updateInfo"]["latest"], "1.1.0", "{demo}");
    assert_eq!(h.calls(), 0, "the list or the check started a CLI");

    // The plan: files are read, nothing is written or started.
    let before = tree_of(&h.home);
    let plan = c.plugin_plan("demo", "claude").await;
    assert_eq!(tree_of(&h.home), before, "the plan wrote");
    assert_eq!(h.calls(), 0, "the plan started a CLI");
    assert_eq!(plan["kind"], "update", "{plan}");
    assert_eq!(plan["title"]["en"], "Update “demo”");
    assert_eq!(plan["title"]["ja"], "「demo」を更新する");
    assert_eq!(plan["files"], j!([]), "{plan}");
    let cmd = &plan["commands"][0];
    assert_eq!(cmd["program"], "claude", "{plan}");
    assert_eq!(
        cmd["args"],
        j!([
            "plugin",
            "update",
            "demo@market",
            "--scope",
            "user",
            "--json"
        ])
    );
    assert_eq!(cmd["cwd"], "~/.acm/run", "{plan}");
    let u = &plan["update"];
    assert_eq!(u["method"], "claudePlugin", "{plan}");
    assert_eq!(u["undo"], "none", "{plan}");
    assert_eq!(u["restart"], true, "{plan}");
    assert_eq!((&u["from"], &u["to"]), (&j!("1.0.0"), &j!("1.1.0")));
    assert_eq!(u["origin"], "demo@market", "{plan}");
    assert_eq!(
        hosts(&plan),
        ["github.com", "registry.npmjs.org", "api.anthropic.com"]
    );
    let p = &u["plugin"];
    assert_eq!(p["harness"], "claude", "{plan}");
    assert_eq!(p["key"], "demo@market", "{plan}");
    assert_eq!(p["brings"]["known"], true, "{plan}");
    assert_eq!(p["brings"]["hooks"], true, "{plan}");
    assert_eq!(p["brings"]["mcpServers"], j!(["demo-server"]), "{plan}");
    assert_eq!(p["brings"]["dependencies"], j!(["left-pad"]), "{plan}");
    assert_eq!(p["brings"]["bin"], true, "{plan}");
    let predicted = p["predicted"].to_string();
    assert!(
        predicted.contains("~/.claude/plugins/installed_plugins.json"),
        "{predicted}"
    );
    let cautions = u["cautions"].to_string();
    assert!(cautions.contains("approval"), "{cautions}");
    let home = h.home.to_string_lossy().replace('\\', "\\\\");
    assert!(!plan.to_string().contains(&home), "a full path: {plan}");

    // Applied: the CLI's answer, its run.
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(
        done["outcome"],
        j!({"kind": "updated", "from": "1.0.0", "to": "1.1.0"}),
        "{done}"
    );
    assert!(done.get("notes").is_none(), "{done}");
    assert!(
        done["backupDir"]
            .as_str()
            .unwrap()
            .starts_with("~/.acm/backups/"),
        "{done}"
    );
    assert_eq!(h.claude_version("demo@market"), "1.1.0");
    let runs = h.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    let run = &runs[0];
    assert_eq!(run["args"], cmd["args"], "{run}");
    assert_eq!(
        PathBuf::from(run["cwd"].as_str().unwrap()),
        h.paths.run_dir()
    );
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], "1", "{run}");
    assert_eq!(run["env"]["DISABLE_AUTOUPDATER"], "1", "{run}");
    assert_eq!(
        run["env"]["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"], "1",
        "{run}"
    );
    assert_eq!(std::fs::read_dir(h.paths.run_dir()).unwrap().count(), 0);

    // Recorded: up to date, by the CLI's word.
    let demo = c.until_plugin_state("demo", "claude", "latest").await;
    let store: Value =
        serde_json::from_slice(&std::fs::read(h.paths.updates_state()).unwrap()).unwrap();
    let rec = &store["plugins"][demo["id"].as_str().unwrap()];
    assert_eq!(rec["latest"], "1.1.0", "{store}");
    assert_eq!(rec["basis"], "cli", "{store}");

    // The backup: an update acm cannot restore, with the copies it keeps.
    let b = backup_of(&c, &done["backupId"]).await;
    assert_eq!(b["kind"], "update", "{b}");
    assert_eq!(b["status"], "applied", "{b}");
    assert_eq!(b["restorable"], false, "{b}");
    assert!(
        b["reason"]["en"]
            .as_str()
            .unwrap()
            .starts_with("acm cannot restore an update made by the official CLI"),
        "{b}"
    );
    assert_eq!(b["title"]["en"], "Update “demo”");
    assert_eq!(b["files"], j!([]), "{b}");
    assert_eq!(
        b["kept"],
        j!([
            "~/.claude/plugins/installed_plugins.json",
            "~/.claude/settings.json"
        ]),
        "{b}"
    );
    let dir = h
        .paths
        .backups_dir()
        .join(done["backupId"].as_str().unwrap());
    assert_eq!(std::fs::read(dir.join("k0.bin")).unwrap(), installed);
    assert_eq!(std::fs::read(dir.join("k1.bin")).unwrap(), settings);
    let v = refused(&c.restore_plan(&b["id"]).await, 422, "not_restorable");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("official CLI"),
        "{v}"
    );

    // Again: the copy offers nothing newer, so the CLI decides.
    let again = c.plugin_plan("demo", "claude").await;
    assert_eq!(again["update"]["from"], "1.1.0", "{again}");
    assert_eq!(again["update"]["to"], "", "{again}");
}

/// Every answer of Claude Code's CLI over HTTP: up to date and skipped
/// succeed (the skip's reason masked in a note); an approval the CLI asks
/// for is refused (422 `cli_refused_command`); a failure, a missing answer,
/// an answer the records do not bear out and changes to other records or
/// to `enabledPlugins` are 502 with the backup's place and the CLI's
/// output. Nothing is undone, and a failure is not recorded.
#[tokio::test]
async fn claude_code_answers_have_their_codes() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    let (_srv, c) = serve_plugins(&h).await;

    let res = c.apply(&c.plugin_plan("uptodate", "claude").await).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(done["outcome"]["kind"], "upToDate", "{done}");
    c.until_plugin_state("uptodate", "claude", "latest").await;

    let res = c.apply(&c.plugin_plan("skipped", "claude").await).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(done["outcome"]["kind"], "skipped", "{done}");
    let notes = done["notes"].to_string();
    assert!(notes.contains("skipped the update"), "{notes}");
    for hidden in ["someone", "u:p", "SECRET"] {
        assert!(!res.text().contains(hidden), "{hidden}: {}", res.text());
    }

    for (name, status, code, says) in [
        ("shown", 422, "cli_refused_command", "needs your approval"),
        ("failed", 502, "cli_failed", "failureCode: not_found"),
        ("nojson", 502, "cli_unexpected", "answer (JSON)"),
        ("liar", 502, "cli_failed", "is not 1.1.0"),
        ("enabled", 502, "cli_unexpected", "enabledPlugins"),
        // Last: it changes every other record.
        ("extra", 502, "cli_unexpected", "other records"),
    ] {
        let plan = c.plugin_plan(name, "claude").await;
        let v = refused(&c.apply(&plan).await, status, code);
        let en = v["message"]["en"].as_str().unwrap();
        assert!(en.contains(says), "{name}: {en}");
        assert_eq!(v["state"]["en"], "acm has not undone anything.", "{v}");
        assert!(v["cliOutput"].is_string(), "{name}: {v}");
        let dir = v["backupDir"].as_str().unwrap();
        assert!(dir.starts_with("~/.acm/backups/"), "{v}");
        let id = dir.trim_start_matches("~/.acm/backups/");
        let b = backup_of(&c, &j!(id)).await;
        assert_eq!(b["status"], "failed", "{name}: {b}");
        assert_eq!(b["restorable"], false, "{name}: {b}");
        // Not recorded as up to date.
        assert_ne!(c.plugin(name, "claude").await["update"], "latest", "{name}");
    }
    // Not undone: what the CLI wrote stays.
    assert_eq!(h.claude_version("demo@market"), "changed-by-the-cli");
    assert_eq!(h.claude_version("extra@market"), "1.1.0");
}

/// What stops an update by a CLI before it starts: the installed record
/// changed after the plan, another program answers to the CLI's name (both
/// 409 `stale`: no CLI started, no backup made), and a file the CLI left
/// in `~/.acm/run` (a caution on the update that left it, then 422
/// `not_updatable` until the folder is empty). Without the CLI on the path
/// the plan is refused.
#[tokio::test]
async fn what_stops_a_cli_update_before_it_starts() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    let (_srv, c) = serve_plugins(&h).await;

    // The record changed (an update outside acm).
    let plan = c.plugin_plan("demo", "claude").await;
    let file = h.paths.claude_installed_plugins();
    let mut v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    v["plugins"]["demo@market"][0]["lastUpdated"] = j!("2026-11-29T00:00:00.000Z");
    std::fs::write(&file, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    let v = refused(&c.apply(&plan).await, 409, "stale");
    assert!(
        v["message"]["en"]
            .as_str()
            .unwrap()
            .contains("~/.claude/plugins/installed_plugins.json"),
        "{v}"
    );
    assert_eq!(h.calls(), 0, "the CLI was started");
    assert!(c.backups().await.is_empty());

    // Another `claude` comes first on the path now.
    let plan = c.plugin_plan("demo", "claude").await;
    let pkg = h.stub.join("node_modules/stub");
    std::fs::copy(pkg.join("claude.js"), pkg.join("other.js")).unwrap();
    let shim = std::fs::read_to_string(h.stub.join("claude.cmd")).unwrap();
    std::fs::write(
        h.stub.join("claude.cmd"),
        shim.replace("stub\\claude.js", "stub\\other.js"),
    )
    .unwrap();
    refused(&c.apply(&plan).await, 409, "stale");
    assert_eq!(h.calls(), 0, "the CLI was started");
    assert!(c.backups().await.is_empty());
    std::fs::write(h.stub.join("claude.cmd"), shim).unwrap();

    // A file left in `~/.acm/run`.
    let res = c.apply(&c.plugin_plan("leaves", "claude").await).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert!(done["notes"].to_string().contains("~/.acm/run"), "{done}");
    let calls = h.calls();
    let plan = c.plugin_plan("demo", "claude").await;
    let v = refused(&c.apply(&plan).await, 422, "not_updatable");
    assert!(
        v["message"]["en"].as_str().unwrap().contains("~/.acm/run"),
        "{v}"
    );
    assert_eq!(h.calls(), calls, "the CLI was started");
    std::fs::remove_file(h.paths.run_dir().join("left-behind.txt")).unwrap();
    let res = c.apply(&c.plugin_plan("demo", "claude").await).await;
    assert_eq!(res.status, 200, "{}", res.text());

    // Without the CLI.
    let bare = h.paths.clone().with_cli_path("");
    let srv = common::start_with_home(LONG, bare).await;
    let c = Client::new(&srv).await;
    let demo = c.plugin("demo", "claude").await;
    assert_eq!(demo["updateInfo"]["canApply"], false, "{demo}");
    let v = refused(
        &c.plugin_plan_of("demo", "claude").await,
        422,
        "not_updatable",
    );
    assert!(
        v["message"]["en"].as_str().unwrap().contains("claude"),
        "{v}"
    );
}

/// Copilot: the plan runs `copilot plugin update` in `~/.acm/run` and
/// names the copies of directory marketplaces' plugins its CLI may clear;
/// the update is recorded; its answers (up to date, failed, a manifest
/// without a version, `enabledPlugins` changed) have their codes, and the
/// copies it clears are cautions of a success. A directory marketplace's
/// plugin is not updated.
#[tokio::test]
async fn a_copilot_plugin_is_updated_by_its_cli() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    let (_srv, c) = serve_plugins(&h).await;

    let d = c.plugin("dplug", "copilot").await;
    assert_eq!(d["updateInfo"]["canApply"], false, "{d}");
    let v = refused(
        &c.plugin_plan_of("dplug", "copilot").await,
        422,
        "not_updatable",
    );
    assert!(
        v["message"]["en"].as_str().unwrap().contains("directory"),
        "{v}"
    );

    let plan = c.plugin_plan("cplug", "copilot").await;
    assert_eq!(plan["title"]["en"], "Update “cplug”");
    let cmd = &plan["commands"][0];
    assert_eq!(cmd["program"], "copilot", "{plan}");
    assert_eq!(cmd["args"], j!(["plugin", "update", "cplug@cmarket"]));
    assert_eq!(cmd["cwd"], "~/.acm/run", "{plan}");
    let u = &plan["update"];
    assert_eq!(u["method"], "copilotPlugin", "{plan}");
    assert_eq!(u["undo"], "none", "{plan}");
    assert_eq!(u["from"], "0.1.0", "{plan}");
    // The GitHub marketplace and Copilot's `gh`: one row each.
    assert_eq!(hosts(&plan), ["github.com", "github.com"]);
    assert_eq!(
        u["plugin"]["cleanup"],
        j!(["~/.copilot/installed-plugins/dirmkt/dplug"]),
        "{plan}"
    );
    assert_eq!(
        u["plugin"]["cleanupEntries"],
        j!(["dplug@dirmkt"]),
        "{plan}"
    );
    assert_eq!(u["plugin"]["cleanupMarkets"], j!(["dirmkt"]), "{plan}");
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(
        done["outcome"],
        j!({"kind": "updated", "from": "0.1.0", "to": "0.2.0"}),
        "{done}"
    );
    assert_eq!(h.copilot_version("cplug"), "0.2.0");
    let run = h.runs().pop().unwrap();
    assert_eq!(
        PathBuf::from(run["cwd"].as_str().unwrap()),
        h.paths.run_dir()
    );
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], Value::Null, "{run}");
    assert_eq!(run["env"]["COPILOT_AUTO_UPDATE"], "false", "{run}");
    c.until_plugin_state("cplug", "copilot", "latest").await;
    let b = backup_of(&c, &done["backupId"]).await;
    assert_eq!(b["restorable"], false, "{b}");
    assert_eq!(
        b["kept"],
        j!([
            "~/.copilot/settings.json",
            "~/.copilot/installed-plugins/cmarket/cplug/plugin.json"
        ]),
        "{b}"
    );

    let res = c.apply(&c.plugin_plan("uptodate-c", "copilot").await).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res)["outcome"]["kind"], "upToDate");
    for (name, code, says) in [
        ("failed-c", "cli_failed", "exit code 1"),
        ("broken-c", "cli_unexpected", "has no version"),
        ("enabled-c", "cli_unexpected", "enabledPlugins"),
    ] {
        let v = refused(
            &c.apply(&c.plugin_plan(name, "copilot").await).await,
            502,
            code,
        );
        let en = v["message"]["en"].as_str().unwrap();
        assert!(en.contains(says), "{name}: {en}");
    }
    // It clears the directory marketplace's copy: a caution of a success.
    let res = c.apply(&c.plugin_plan("purge-c", "copilot").await).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_eq!(done["outcome"]["kind"], "updated", "{done}");
    let notes = done["notes"].to_string();
    assert!(
        notes.contains("~/.copilot/installed-plugins/dirmkt/dplug"),
        "{notes}"
    );
    assert!(notes.contains("dplug@dirmkt"), "{notes}");
}

/// An update by a CLI whose client hangs up while the CLI runs (a slow
/// stand-in) runs to its end and is recorded; stopping the checks does not
/// stop it.
#[tokio::test]
async fn a_cli_update_runs_to_its_end_when_the_client_hangs_up() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    h.slow_claude(2_000);
    let (_srv, c) = serve_plugins(&h).await;
    let plan = c.plugin_plan("demo", "claude").await;
    let body = serde_json::to_vec(&j!({"digest": plan["digest"]})).unwrap();
    let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    let mut sock = raw_post(&c, &path, &body).await;
    // The backup is made right before the CLI starts.
    let backups = h.paths.backups_dir();
    wait_until("the backup", || {
        std::fs::read_dir(&backups).is_ok_and(|mut d| d.next().is_some())
    })
    .await;
    sock.shutdown().await.unwrap();
    drop(sock);
    let res = c.post_empty("/api/updates/cancel").await;
    assert_eq!(json(&res), j!({"ok": true, "running": false}));
    assert_eq!(
        h.claude_version("demo@market"),
        "1.0.0",
        "the CLI ended before the client left"
    );
    // Read while the CLI may be writing it: what does not parse yet waits.
    let file = h.paths.claude_installed_plugins();
    wait_until("the update", || {
        std::fs::read(&file).ok().is_some_and(|b| {
            serde_json::from_slice::<Value>(&b)
                .is_ok_and(|v| v["plugins"]["demo@market"][0]["version"] == "1.1.0")
        })
    })
    .await;
    c.until_plugin_state("demo", "claude", "latest").await;
    let b = &c.backups().await[0];
    assert_eq!(b["status"], "applied", "{b}");
}

/// The plans of CLI updates count among the two plans of updates held,
/// the oldest going first.
#[tokio::test]
async fn cli_plans_count_among_the_held_update_plans() {
    let _programs = TIMED.read().await;
    let h = PluginHome::new("update_api-", cli_stub::install);
    let (_srv, c) = serve_plugins(&h).await;
    let p1 = c.plugin_plan("demo", "claude").await;
    let p2 = c.plugin_plan("uptodate", "claude").await;
    let p3 = c.plugin_plan("cplug", "copilot").await;
    refused(&c.apply(&p1).await, 404, "plan_not_found");
    let res = c.apply(&p3).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let res = c.apply(&p2).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(h.calls(), 2);
}

// ---- the stand-in in the real binary --------------------------------------------------------

struct Launched {
    child: Child,
    port: u16,
    code: String,
    /// The lines before the URL.
    before: Vec<String>,
}

impl Drop for Launched {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Runs `exe` on the fake home `home` with `ACM_TEST_GITHUB_BASE=base`, and
/// waits for its URL.
fn launch(exe: &Path, home: &Path, base: &str) -> Launched {
    let mut child = Command::new(exe)
        .arg("--no-browser")
        .env("ACM_HOME", home)
        .env("ACM_LANG", "ja")
        .env("ACM_TEST_GITHUB_BASE", base)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn acm");
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut before = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = rx.recv_timeout(left) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("acm printed no URL in time: {before:?}");
        };
        let url = line
            .strip_prefix("URL: http://127.0.0.1:")
            .and_then(|r| r.split_once("/?code="));
        if let Some((port, code)) = url {
            return Launched {
                port: port.parse().unwrap(),
                code: code.trim().to_string(),
                child,
                before,
            };
        }
        before.push(line);
    }
}

/// A debug build on a fake home asks the stand-in that
/// `ACM_TEST_GITHUB_BASE` names; another kind of address is ignored (and
/// the log says so). Without a fake home it is ignored too (the unit test
/// of `server::test_github_port`: a test never runs acm on the real home).
#[tokio::test]
async fn a_debug_build_on_a_fake_home_asks_the_stand_in() {
    let s = scenario().await;
    let exe = Path::new(env!("CARGO_BIN_EXE_acm"));
    let acm = launch(exe, s.paths.home(), &s.gh.base());
    assert!(
        acm.before
            .iter()
            .any(|l| l.contains("テスト用に、GitHub の代わりに")),
        "{:?}",
        acm.before
    );
    let cookie = login(acm.port, &acm.code).await;
    let c = Client {
        port: acm.port,
        cookie,
    };
    let report = c.check(&j!({})).await;
    assert_eq!(report["available"], 3, "{report}");
    assert_eq!(s.gh.seen(), vec![tree_path(SLUG, "HEAD")]);
    drop(acm);

    // Not a local stand-in: ignored before anything is asked (no check
    // here: it would ask GitHub itself).
    let other = tempfile::tempdir().unwrap();
    let acm = launch(exe, other.path(), "https://example.com");
    assert!(
        acm.before
            .iter()
            .any(|l| l.contains("ACM_TEST_GITHUB_BASE を無視しました")),
        "{:?}",
        acm.before
    );
}

// ---- memory -------------------------------------------------------------------------------

/// The resident memory of acm with two update plans of the largest size
/// held (8 MiB each, old and new states together). Run by hand:
///
/// ```text
/// cargo test -p acm-app --test update_api -- --ignored --nocapture memory
/// ```
///
/// `ACM_MEASURE_EXE` names another build of acm to measure (a release
/// build with `debug-assertions`, so that it takes the stand-in).
#[tokio::test]
#[ignore = "a measurement, run by hand"]
async fn memory_with_two_held_update_plans() {
    const FILE: usize = 2_090_000;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let paths = Paths::from_home(&home);
    let gh = GithubStandIn::start().await;
    let big = |seed: u8| -> Vec<u8> {
        (0..FILE)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    };
    let mut entries = Vec::new();
    for (n, name) in ["big1", "big2", "big3"].iter().enumerate() {
        let slug = format!("m/{name}");
        let folder = format!("skills/{name}");
        let n = n as u8 * 10;
        let old = Repo::default()
            .with(&format!("{folder}/SKILL.md"), &skill_md(name, "v1"))
            .with_bytes(&format!("{folder}/a.bin"), big(n))
            .with_bytes(&format!("{folder}/b.bin"), big(n + 1));
        let new = old
            .clone()
            .with_bytes(&format!("{folder}/a.bin"), big(n + 2))
            .with_bytes(&format!("{folder}/b.bin"), big(n + 3));
        gh.publish(&slug, &old, OLD);
        gh.publish(&slug, &new, NEW);
        install(&paths, name, &old, &folder);
        entries.push((*name, lock_entry(&slug, &folder, &old.folder_sha(&folder))));
    }
    write_lock(&paths, &entries);

    let exe = std::env::var_os("ACM_MEASURE_EXE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_acm")));
    let acm = launch(&exe, &home, &gh.base());
    let pid = acm.child.id();
    let cookie = login(acm.port, &acm.code).await;
    let c = Client {
        port: acm.port,
        cookie,
    };
    let memory = || {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$p = Get-Process -Id {pid}; \"$($p.WorkingSet64) $($p.PrivateMemorySize64) $($p.PeakWorkingSet64)\""
                ),
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let _ = c.assets().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!("exe: {}", exe.display());
    println!("working set, private, peak (bytes)");
    println!("after a scan:       {}", memory());
    let mut sizes = Vec::new();
    for name in ["big1", "big2"] {
        let plan = c.plan(name).await;
        sizes.push(plan["update"]["folder"]["modified"].clone());
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!(
        "two plans held:     {} (files changed: {sizes:?})",
        memory()
    );
    let _ = c.plan("big3").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!("a third (one goes): {}", memory());
    let held = 2 * 2 * 2 * FILE;
    println!("held bytes of two plans: {held} (+ the lock file's)");
}
