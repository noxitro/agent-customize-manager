//! The English of every answer the server gives, over HTTP, on the fake
//! HOME (`crates/core/tests/fixture`, whose names and paths are all ASCII):
//!
//! - the listing and every asset's content, as the fixture is and broken
//!   in many ways (broken JSON, JSONC and TOML, a broken ledger, a plugin
//!   without its install path, a credential file reached as an agent);
//! - every plan, on and off, for every asset and every harness (Strata, the
//!   project's MCP servers, a `.mcp.json` server acm does not switch, the
//!   plugins without a CLI; the refusals and "nothing to do" included);
//! - applications that work, that go stale, whose approval is wrong, that
//!   meet a stand-in CLI that changes nothing, fails or changes too much,
//!   and one whose check fails and cannot be rolled back;
//! - the backups (with three manifests written before `subject`: the two
//!   title shapes acm wrote, and one of neither) and their restore plans;
//! - the marketplace (no network), the guard's refusals, an unknown API,
//!   and the pages and plain-text answers with `Accept-Language: en`;
//! - the updates (P5): checks without the network and against a local
//!   stand-in for GitHub (outdated, not found, rate limited), stopping a
//!   check, the update plan of every asset (and every refusal), an applied
//!   update, its backup and restore plan, the backups of updates acm cannot
//!   restore, and the bad requests of the new routes;
//! - the updates by git (P5c), with the real git in an emptied environment
//!   on a fake home under cargo's folder for test files (`common::GitHome`,
//!   bare remotes in that home): every state a check finds, every refusal
//!   of a plan, the plan, what stops its application, the fast-forward, its
//!   backup, the undo and its refusals, and putting the update back;
//! - the updates of plugins by their official CLIs (P5d), with the stand-in
//!   CLIs (`common::PluginHome`): every plan, every answer of the CLIs,
//!   what stops one before it starts, the backups and their refused
//!   restore plans, and the plans without the CLI;
//! - the marketplaces (stage M, `common::PluginHome`): the rows with their
//!   notes and what can be added, a removal plan or its refusal of every
//!   row, every way an addition is refused, applications that work, fail or
//!   do too much, a stale one, Copilot's list (held, and failed), the
//!   backups and their refused restore plans, and all of it without the
//!   CLIs.
//!
//! Every sentence (`{"ja": "…", "en": "…"}`) is walked: when the Japanese
//! holds Japanese, the English is there, holds none and is not the
//! Japanese; when it holds none, neither does the English. Any other
//! string holds no Japanese either (a sentence that went through a
//! `String`). The one exception is the old title of neither shape: it
//! keeps its words in both languages, and is allowed by its JSON pointer.

#[path = "../../core/tests/cli_stub/mod.rs"]
mod cli_stub;
mod common;
#[path = "../../core/tests/fixture/mod.rs"]
mod fixture;

use std::collections::BTreeSet;
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use acm_app::rawhttp::{Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::market::net::Policy;
use acm_core::model::UpdateMethod;
use acm_core::paths::Paths;
use acm_core::text::has_japanese;
use acm_core::write::engine::{Hooks, Manifest, PlanKind, Snap};
use acm_core::write::subject::{GitUndo, Subject, UpdateSubject};
use common::{
    Answer, GitHome, GithubStandIn, PluginHome, RELAUNCH_SECRET, Repo, install, json, lock_entry,
    login, send, skill_md, start_with_github, start_with_home, tree_path, write_lock,
};
use serde_json::{Map, Value, json as j};
use tokio::net::TcpListener;

const LONG: Duration = Duration::from_secs(600);

/// The old title of neither shape (it stays as it was written).
const HAND_TITLE: &str = "手で書いた題名";
const HAND_ID: &str = "20260101-000000-000003";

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

    async fn id_of(&self, kind: &str, name: &str) -> String {
        self.assets().await["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == kind && a["name"] == name)
            .unwrap_or_else(|| panic!("{kind} {name}"))["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn plan(&self, kind: &str, name: &str, on: bool) -> Value {
        let id = self.id_of(kind, name).await;
        let res = self
            .post("/api/plans", &j!({"assetId": id, "enabled": on}))
            .await;
        assert_eq!(res.status, 200, "{kind} {name}: {}", res.text());
        json(&res)
    }

    async fn apply(&self, plan: &Value) -> Response {
        let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
        self.post(&path, &j!({"digest": plan["digest"]})).await
    }
}

/// What the walk found wrong, and what it saw (so a walk that sees
/// nothing fails too).
#[derive(Default)]
struct English {
    bad: Vec<String>,
    answers: usize,
    sentences: usize,
    codes: BTreeSet<String>,
}

fn is_text(m: &Map<String, Value>) -> bool {
    m.len() == 2
        && m.get("ja").is_some_and(Value::is_string)
        && m.get("en").is_some_and(Value::is_string)
}

impl English {
    /// One JSON answer. `allowed`: the JSON pointers of the sentences that
    /// may keep their Japanese (the old title of neither shape).
    fn check(&mut self, what: &str, v: &Value, allowed: &[String]) {
        self.answers += 1;
        self.walk(what, "", v, allowed);
        if let Some(code) = v.get("error").and_then(Value::as_str) {
            self.codes.insert(code.to_string());
            let lines = v["lines"].as_array().map_or(0, Vec::len);
            if lines == 0 {
                self.bad
                    .push(format!("{what}: an error without lines: {v}"));
            }
            if !v
                .get("message")
                .and_then(Value::as_object)
                .is_some_and(is_text)
            {
                self.bad
                    .push(format!("{what}: an error without its message: {v}"));
            }
        }
    }

    fn walk(&mut self, what: &str, at: &str, v: &Value, allowed: &[String]) {
        match v {
            Value::Object(m) if is_text(m) => {
                self.sentences += 1;
                if allowed.iter().any(|a| a == at) {
                    return;
                }
                let (ja, en) = (m["ja"].as_str().unwrap(), m["en"].as_str().unwrap());
                // An English without Japanese is never the Japanese of a
                // sentence that holds some.
                let why = if has_japanese(en) {
                    Some("Japanese in the English")
                } else if has_japanese(ja) && en.trim().is_empty() {
                    Some("no English")
                } else {
                    None
                };
                if let Some(why) = why {
                    self.bad.push(format!("{what} {at}: {why}: {v}"));
                }
            }
            Value::Object(m) => {
                for (k, v) in m {
                    self.walk(what, &format!("{at}/{k}"), v, allowed);
                }
            }
            Value::Array(a) => {
                for (i, v) in a.iter().enumerate() {
                    self.walk(what, &format!("{at}/{i}"), v, allowed);
                }
            }
            Value::String(s) if has_japanese(s) => {
                self.bad
                    .push(format!("{what} {at}: Japanese outside a sentence: {s:?}"));
            }
            _ => {}
        }
    }

    /// A text answer outside the API (a page or a plain-text error).
    fn page(&mut self, what: &str, res: &Response) {
        self.answers += 1;
        let text = res.text();
        if has_japanese(&text) {
            self.bad.push(format!("{what}: Japanese in {text:?}"));
        }
    }

    fn assert_clean(&self) {
        assert!(
            self.bad.is_empty(),
            "{} problems ({} answers, {} sentences):\n{}",
            self.bad.len(),
            self.answers,
            self.sentences,
            self.bad.join("\n")
        );
    }
}

/// The walk itself, on a made-up answer.
#[test]
fn the_walk_finds_what_it_should() {
    let v = j!({
        "ok": {"ja": "日本語", "en": "English"},
        "plain": {"ja": "ascii", "en": "ascii"},
        "same": {"ja": "日本語", "en": "日本語"},
        "empty": {"ja": "日本語", "en": ""},
        "mixed": [{"ja": "a", "en": "あ"}],
        "string": "文字列",
        "old": {"ja": "古い", "en": "古い"},
        "error": "x",
        "lines": [],
        "message": "not a sentence",
    });
    let mut e = English::default();
    e.check("made up", &v, &["/old".to_string()]);
    let found: BTreeSet<&str> = e
        .bad
        .iter()
        .map(|b| b.split(": ").nth(1).unwrap_or(""))
        .collect();
    assert_eq!(e.bad.len(), 6, "{:#?}", e.bad);
    assert_eq!(
        found,
        BTreeSet::from([
            "no English",
            "Japanese in the English",
            "Japanese outside a sentence",
            "an error without lines",
            "an error without its message",
        ]),
        "{:#?}",
        e.bad
    );
    assert_eq!(e.sentences, 6);
}

/// The listing, the content of every asset, and every plan (on and off,
/// for all harnesses and for each one).
async fn walk_listing(c: &Client, e: &mut English, what: &str) {
    let assets = c.assets().await;
    e.check(&format!("{what}: assets"), &assets, &[]);
    for a in assets["assets"].as_array().unwrap() {
        let id = a["id"].as_str().unwrap();
        let name = format!("{} {}", a["kind"], a["name"]);
        let res = c.get(&format!("/api/assets/{id}/content")).await;
        e.check(&format!("{what}: content of {name}"), &json(&res), &[]);
        let mut only: BTreeSet<Option<String>> = BTreeSet::from([None]);
        for r in a["readers"].as_array().unwrap() {
            only.insert(r["harness"].as_str().map(str::to_string));
        }
        for on in [false, true] {
            for h in &only {
                let mut body = j!({"assetId": id, "enabled": on});
                if let Some(h) = h {
                    body["harnesses"] = j!([h]);
                }
                let res = c.post("/api/plans", &body).await;
                let v = json(&res);
                e.check(&format!("{what}: plan {name} {on} {h:?}"), &v, &[]);
                if res.status != 200 && v["error"] == "not_switchable" && a["name"] == "dsh-skill" {
                    for l in ["ja", "en"] {
                        let m = v["message"][l].as_str().unwrap_or_default();
                        if !m.contains("Strata") {
                            e.bad
                                .push(format!("{what}: {name}: message.{l} lacks Strata: {v}"));
                        }
                    }
                }
            }
        }
    }
}

/// The fixture as it is: no CLI, so the plugins cannot be switched.
#[tokio::test]
async fn the_listing_and_every_plan_read_in_english() {
    let fx = fixture::build();
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();
    walk_listing(&c, &mut e, "as it is").await;
    e.assert_clean();
    for code in ["not_switchable", "nothing_to_do"] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
    assert!(e.sentences > 100, "{} sentences", e.sentences);
}

fn w(home: &Path, rel: &str, text: &str) {
    fixture::write(&home.join(rel), text);
}

/// The fixture broken in many ways.
#[tokio::test]
async fn a_broken_home_reads_in_english() {
    let fx = fixture::build();
    let h = &fx.home;
    w(h, ".copilot/mcp-config.json", "{ broken");
    w(h, ".codex/config.toml", "[mcp_servers.x\n");
    w(
        h,
        ".config/opencode/opencode.jsonc",
        "{\n  // x\n  \"mcp\": {\n",
    );
    w(
        h,
        ".config/opencode/opencode.json",
        r#"{"mcp": [], "plugin": "x"}"#,
    );
    w(
        h,
        "AppData/Roaming/Code/User/mcp.json",
        r#"{"servers":"nope"}"#,
    );
    w(
        h,
        ".claude/plugins/cache/market/demo/1.0.0/.claude-plugin/plugin.json",
        "{ nope",
    );
    w(
        h,
        ".claude/plugins/marketplaces/market/.claude-plugin/marketplace.json",
        "[",
    );
    let installed = fs::read_to_string(h.join(".claude/plugins/installed_plugins.json"))
        .unwrap()
        .replacen(
            "\"plugins\": {",
            "\"plugins\": {\n    \"nopath@market\": [{\"scope\": \"user\"}],",
            1,
        );
    w(h, ".claude/plugins/installed_plugins.json", &installed);
    w(
        h,
        "proj/.claude/settings.local.json",
        r#"{"disabledMcpjsonServers":["proj-sse"]}"#,
    );
    w(h, ".codex/agents/bad.toml", "[broken");
    w(
        h,
        ".strata/data/state.json",
        r#"{"agentTools": {"custom": [{"kind": "server"}]}}"#,
    );
    w(h, ".acm/disabled/ledger.json", "{");
    fs::hard_link(
        h.join(".claude/.credentials.json"),
        h.join(".claude/agents/hard.md"),
    )
    .unwrap();

    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();
    walk_listing(&c, &mut e, "broken").await;
    e.assert_clean();
    let errors = c.assets().await;
    let harness_errors: usize = errors["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["errors"].as_array().map_or(0, Vec::len))
        .sum();
    assert!(harness_errors >= 5, "{errors}");
}

/// A manifest the way the versions before `subject` wrote it: one file,
/// absent before and `x` after.
fn old_manifest(paths: &Paths, id: &str, title: &str, file: &Path) {
    let dir = paths.backups_dir().join(id);
    fs::create_dir_all(&dir).unwrap();
    let v = j!({
        "version": 1,
        "id": id,
        "createdAt": "2026-01-01T00:00:00Z",
        "kind": "toggle",
        "title": title,
        "status": "applied",
        "entries": [{
            "path": file,
            "role": "file",
            "before": "absent",
            "beforeDigest": Snap::Absent.digest(),
            "afterDigest": Snap::File(b"x".to_vec()).digest(),
        }],
    });
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&v).unwrap(),
    )
    .unwrap();
}

/// The fixture with the stand-in CLIs, Claude Code plugins whose names
/// drive them (`noop`, `extra`, `fail`; see `cli_stub/stub.js`) and three
/// old manifests.
fn cli_home() -> (fixture::Fixture, Paths) {
    let fx = fixture::build();
    let stub = fx.home.join("stub-bin");
    let paths = fx.paths.clone().with_cli_path(cli_stub::install(&stub));
    let file = paths.claude_installed_plugins();
    let mut v: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut settings: Value =
        serde_json::from_slice(&fs::read(paths.claude_settings()).unwrap()).unwrap();
    for name in ["noop", "extra", "fail"] {
        let install = fx
            .home
            .join(".claude/plugins/cache/market")
            .join(name)
            .join("1.0.0");
        fs::create_dir_all(&install).unwrap();
        let key = format!("{name}@market");
        v["plugins"][&key] = j!([{
            "scope": "user", "installPath": install, "version": "1.0.0",
            "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z"
        }]);
        settings["enabledPlugins"][&key] = j!(true);
    }
    fs::write(&file, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    fs::write(
        paths.claude_settings(),
        serde_json::to_vec(&settings).unwrap(),
    )
    .unwrap();

    let old = fx.home.join("old-notes").join("x.txt");
    fixture::write(&old, "x");
    for (id, title) in [
        (
            "20260101-000000-000001",
            "「old-skill」を Claude Code で無効にする",
        ),
        (
            "20260101-000000-000002",
            "バックアップから戻す: 「old-srv」を Claude Code・Codex で有効にする",
        ),
        (HAND_ID, HAND_TITLE),
    ] {
        old_manifest(&paths, id, title, &old);
    }
    (fx, paths)
}

/// The error answer names the backup folder in both languages.
fn names_the_backup(e: &mut English, what: &str, v: &Value) {
    for l in ["ja", "en"] {
        let m = v["message"][l].as_str().unwrap_or_default();
        if !m.contains("~/.acm/backups/") {
            e.bad
                .push(format!("{what}: message.{l} lacks the backup: {v}"));
        }
    }
    if !v["backupDir"]
        .as_str()
        .is_some_and(|d| d.starts_with("~/.acm/backups/"))
    {
        e.bad.push(format!("{what}: no backupDir: {v}"));
    }
}

/// Applications (fine, stale, a wrong approval, CLIs that fail), the
/// backups and their restore plans, the marketplace, the guard, an unknown
/// API and the pages.
#[tokio::test]
async fn writes_backups_and_refusals_read_in_english() {
    let (_fx, paths) = cli_home();
    let srv = start_with_home(LONG, paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();

    // The plugins can be switched now: their plans run the CLI.
    walk_listing(&c, &mut e, "with the CLI").await;
    let demo = c.plan("plugin", "demo", false).await;
    assert!(demo["commands"][0]["runner"].is_string(), "{demo}");

    // Fine: a file and a CLI.
    for (kind, name) in [("skill", "cop-only"), ("plugin", "demo")] {
        let plan = c.plan(kind, name, false).await;
        let res = c.apply(&plan).await;
        assert_eq!(res.status, 200, "{name}: {}", res.text());
        e.check(&format!("apply {name}"), &json(&res), &[]);
    }

    // A wrong approval, then the plan is gone.
    let plan = c.plan("skill", "real-skill", false).await;
    let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    let res = c.post(&path, &j!({"digest": "0".repeat(64)})).await;
    assert_eq!(res.status, 409, "{}", res.text());
    e.check("wrong digest", &json(&res), &[]);
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 404, "{}", res.text());
    e.check("plan gone", &json(&res), &[]);

    // Stale: the file changed after the plan.
    let plan = c.plan("mcp", "local-http", false).await;
    let file = paths.claude_json();
    let changed = fs::read_to_string(&file)
        .unwrap()
        .replace("\"numStartups\": 3", "\"numStartups\": 9");
    fs::write(&file, changed).unwrap();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 409, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "stale");
    e.check("stale", &v, &[]);

    // Stand-in CLIs that do not reach the state asked for.
    for (name, code) in [
        ("noop", "cli_failed"),
        ("fail", "cli_failed"),
        ("extra", "cli_unexpected"),
    ] {
        let plan = c.plan("plugin", name, false).await;
        let res = c.apply(&plan).await;
        assert_eq!(res.status, 502, "{name}: {}", res.text());
        let v = json(&res);
        assert_eq!(v["error"], code, "{name}");
        e.check(&format!("cli {name}"), &v, &[]);
        names_the_backup(&mut e, name, &v);
        if !v["state"].is_object() {
            e.bad.push(format!("cli {name}: no state: {v}"));
        }
    }

    // The backups: the new ones and the three old ones.
    let list = json(&c.get("/api/backups").await);
    let backups = list["backups"].as_array().unwrap();
    let hand = backups
        .iter()
        .position(|b| b["id"] == HAND_ID)
        .expect("the old backup of neither shape is listed");
    assert_eq!(backups[hand]["title"]["en"], HAND_TITLE);
    e.check("backups", &list, &[format!("/backups/{hand}/title")]);
    for (id, en) in [
        (
            "20260101-000000-000001",
            "Disable “old-skill” in Claude Code",
        ),
        (
            "20260101-000000-000002",
            "Restore from backup: Enable “old-srv” in Claude Code, Codex",
        ),
    ] {
        let b = backups.iter().find(|b| b["id"] == id).unwrap();
        assert_eq!(b["title"]["en"], en, "{id}");
    }
    let ids: Vec<String> = backups
        .iter()
        .map(|b| b["id"].as_str().unwrap().to_string())
        .collect();
    for id in &ids {
        let res = c
            .post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await;
        let v = json(&res);
        let allowed = if id == HAND_ID {
            vec!["/title".to_string()]
        } else {
            Vec::new()
        };
        e.check(&format!("restore plan of {id}"), &v, &allowed);
        if id == HAND_ID {
            assert_eq!(
                v["title"]["en"],
                format!("Restore from backup: {HAND_TITLE}"),
                "{v}"
            );
        }
    }
    // A restore of a restore counts instead of nesting.
    let cop = backups
        .iter()
        .find(|b| b["title"]["en"] == "Disable “cop-only” in Copilot")
        .unwrap_or_else(|| panic!("{list}"));
    let res = c
        .post_empty(&format!(
            "/api/backups/{}/restore-plan",
            cop["id"].as_str().unwrap()
        ))
        .await;
    let restore = json(&res);
    let res = c.apply(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let again = json(&res)["backupId"].as_str().unwrap().to_string();
    let res = c
        .post_empty(&format!("/api/backups/{again}/restore-plan"))
        .await;
    let v = json(&res);
    e.check("restore of a restore", &v, &[]);
    assert_eq!(
        v["title"]["en"], "Restore from backup (×2): Disable “cop-only” in Copilot",
        "{v}"
    );
    let res = c
        .post_empty("/api/backups/20200101-000000-000000/restore-plan")
        .await;
    assert_eq!(res.status, 404);
    e.check("no such backup", &json(&res), &[]);
    // The glossary's “was not found” (the same sentence as the engine's).
    assert_eq!(json(&res)["message"]["en"], "This backup was not found.");

    // The marketplace without the network.
    let market = json(&c.get("/api/market").await);
    e.check("market", &market, &[]);
    for i in market["items"].as_array().into_iter().flatten() {
        let res = c
            .get(&format!("/api/market/items/{}", i["id"].as_str().unwrap()))
            .await;
        e.check("market item", &json(&res), &[]);
    }
    let res = c.post_empty("/api/market/refresh").await;
    e.check("market refresh", &json(&res), &[]);
    let res = c.get("/api/market/items/nope").await;
    assert_eq!(res.status, 404);
    e.check("no such item", &json(&res), &[]);
    assert_eq!(
        json(&res)["message"]["en"],
        "This listing was not found. Reload the list."
    );

    // The guard, bad requests and an unknown API.
    let res = send(c.port, Request::new("GET", "/api/assets", c.port)).await;
    assert_eq!(res.status, 401);
    e.check("401", &json(&res), &[]);
    let res = send(
        c.port,
        Request::new("POST", "/api/plans", c.port)
            .header("Cookie", c.cookie.clone())
            .header("Origin", "http://evil.example"),
    )
    .await;
    assert_eq!(res.status, 403);
    e.check("403", &json(&res), &[]);
    let res = c.post("/api/plans", &j!({"assetId": 1})).await;
    assert_eq!(res.status, 422);
    e.check("422", &json(&res), &[]);
    let res = c
        .post("/api/plans", &j!({"assetId": "../x", "enabled": true}))
        .await;
    assert_eq!(res.status, 404);
    e.check("no such asset", &json(&res), &[]);
    assert_eq!(
        json(&res)["message"]["en"],
        "This asset was not found. Reload the list."
    );
    let res = c.get("/api/nope").await;
    assert_eq!(res.status, 404);
    e.check("unknown API", &json(&res), &[]);

    // The pages and plain-text answers in English.
    let port = c.port;
    let en = |method: &'static str, path: &'static str| {
        Request::new(method, path, port).header("Accept-Language", "en-US,en;q=0.9")
    };
    let res = send(port, en("GET", "/")).await;
    assert_eq!(res.status, 401);
    assert!(res.text().contains("<html lang=\"en\">"), "{}", res.text());
    e.page("page without a session", &res);
    let code = format!("/?code={}", "0".repeat(32));
    let res = send(
        port,
        Request::new("GET", &code, port).header("Accept-Language", "en"),
    )
    .await;
    assert_eq!(res.status, 403);
    e.page("used code", &res);
    let res = send(port, en("GET", "/assets/missing.js")).await;
    assert_eq!(res.status, 404);
    e.page("404", &res);
    let res = send(port, en("POST", "/")).await;
    assert_eq!(res.status, 405);
    e.page("405", &res);
    let res = send(port, en("GET", "/").host(Some("evil.example:80"))).await;
    assert_eq!(res.status, 421);
    e.page("421", &res);

    e.assert_clean();
    for code in [
        "not_switchable",
        "nothing_to_do",
        "digest_mismatch",
        "plan_not_found",
        "stale",
        "cli_failed",
        "cli_unexpected",
        "unauthorized",
        "forbidden_origin",
        "bad_request",
        "not_found",
    ] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
}

/// A check after the write that fails, and a file another program changed
/// meanwhile: the rollback leaves it, and says so in English.
#[tokio::test]
async fn a_failed_rollback_reads_in_english() {
    let fx = fixture::build();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let hooks = Hooks {
        after_write: Some(Box::new(|p: &Path| {
            if p.ends_with("settings.json") {
                fs::write(p, b"{}").unwrap();
            }
        })),
        ..Hooks::default()
    };
    let srv = server::start_with_hooks(
        listener,
        RELAUNCH_SECRET.into(),
        LONG,
        fx.paths.clone(),
        Policy::deny_all(),
        hooks,
    )
    .await
    .unwrap();
    let c = Client::new(&srv).await;
    let mut e = English::default();
    let plan = c.plan("skill", "cop-only", false).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 500, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "rollback_failed");
    e.check("rollback", &v, &[]);
    names_the_backup(&mut e, "rollback", &v);
    assert_eq!(v["left"], j!(["~/.copilot/settings.json"]), "{v}");
    e.assert_clean();
}

// ---- the updates (P5) ------------------------------------------------------------------

/// A backup of an update written by hand (`method`, by `program`).
fn update_backup(paths: &Paths, id: &str, subject: UpdateSubject, program: &str) {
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
        commands: vec![program.to_string()],
        kept: Vec::new(),
    };
    let dir = paths.backups_dir().join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&m).unwrap(),
    )
    .unwrap();
}

fn update_subject(name: &str, method: UpdateMethod) -> UpdateSubject {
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

/// Every asset's update plan (the refusals included).
async fn walk_update_plans(c: &Client, e: &mut English, what: &str) {
    let assets = c.assets().await;
    for a in assets["assets"].as_array().unwrap() {
        let id = a["id"].as_str().unwrap();
        let name = format!("{} {}", a["kind"], a["name"]);
        let res = c.post("/api/update-plans", &j!({"assetId": id})).await;
        e.check(&format!("{what}: update plan of {name}"), &json(&res), &[]);
    }
}

/// The fixture without the network: the check, the list after it, every
/// update plan, stopping a check, the backups of updates acm cannot
/// restore, and the bad requests of the new routes.
#[tokio::test]
async fn updates_without_the_network_read_in_english() {
    let fx = fixture::build();
    update_backup(
        &fx.paths,
        "20260101-000000-00000a",
        update_subject("demo", UpdateMethod::ClaudePlugin),
        "claude",
    );
    let mut git = update_subject("tools", UpdateMethod::Git);
    git.git = Some(GitUndo {
        toplevel: fx.home.join("repos/tools"),
        git_dir: fx.home.join("repos/tools/.git"),
        branch: "main".into(),
        remote: "origin".into(),
        host: "example.com".into(),
        from: "a".repeat(40),
        to: "b".repeat(40),
    });
    update_backup(&fx.paths, "20260101-000000-00000b", git, "git");
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();

    let res = c.post("/api/updates/check", &j!({})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    e.check("check without the network", &json(&res), &[]);
    let after = c.assets().await;
    assert!(
        !after["updates"]["failed"].as_array().unwrap().is_empty(),
        "{after}"
    );
    e.check("assets after the check", &after, &[]);
    walk_update_plans(&c, &mut e, "without the network").await;
    let res = c.post_empty("/api/updates/cancel").await;
    e.check("cancel", &json(&res), &[]);

    let list = json(&c.get("/api/backups").await);
    e.check("backups of updates", &list, &[]);
    for id in ["20260101-000000-00000a", "20260101-000000-00000b"] {
        let res = c
            .post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await;
        assert_eq!(res.status, 422, "{id}: {}", res.text());
        e.check(&format!("restore plan of {id}"), &json(&res), &[]);
    }

    let bad: [(&str, &[u8]); 5] = [
        ("/api/updates/check", b"[1]"),
        ("/api/updates/check", br#"{"assetIds": ["../x"]}"#),
        ("/api/update-plans", b"{}"),
        ("/api/update-plans", br#"{"assetId": "../x"}"#),
        ("/api/update-plans", br#"{"assetId": "0123456789abcdef"}"#),
    ];
    for (path, body) in bad {
        let res = c.post_bytes(path, body.to_vec()).await;
        assert!(res.status >= 400, "{path}: {}", res.text());
        e.check(&format!("bad request to {path}"), &json(&res), &[]);
    }

    e.assert_clean();
    for code in [
        "not_updatable",
        "fetch_failed",
        "not_restorable",
        "unsupported",
        "bad_request",
        "not_found",
    ] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
}

/// Against a local stand-in for GitHub: outdated, not found and rate
/// limited, an update plan (one that overwrites a file changed here), its
/// application, its backup and restore plan.
#[tokio::test]
async fn updates_against_github_read_in_english() {
    const OLD: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    const NEW: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let paths = Paths::from_home(&home);
    let old = Repo::default()
        .with("skills/pdf/SKILL.md", &skill_md("pdf", "v1"))
        .with("skills/pdf/run.sh", "echo 1\n")
        .with("skills/pdf/notes.md", "mine\n");
    let new = old
        .clone()
        .with("skills/pdf/SKILL.md", &skill_md("pdf", "v2"))
        .with("skills/pdf/run.sh", "echo 2\n")
        .with("skills/pdf/notes.md", "theirs\n")
        .with("skills/pdf/added/more.md", "more\n");
    let gh = GithubStandIn::start().await;
    gh.publish("o/r", &old, OLD);
    gh.publish("o/r", &new, NEW);
    install(&paths, "pdf", &old, "skills/pdf");
    // Changed here too: the update overwrites it (and says so); a file
    // added here stays.
    fs::write(paths.shared_skills().join("pdf/notes.md"), "changed here\n").unwrap();
    fs::write(paths.shared_skills().join("pdf/local.md"), "local\n").unwrap();
    let gone = Repo::default().with("skills/gone/SKILL.md", &skill_md("gone", "v1"));
    install(&paths, "gone", &gone, "skills/gone");
    write_lock(
        &paths,
        &[
            (
                "pdf",
                lock_entry("o/r", "skills/pdf", &old.folder_sha("skills/pdf")),
            ),
            (
                "gone",
                lock_entry("q/gone", "skills/gone", &gone.folder_sha("skills/gone")),
            ),
        ],
    );
    let srv = start_with_github(LONG, paths.clone(), &gh, server::Options::default()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();

    e.check("assets before a check", &c.assets().await, &[]);
    let res = c.post("/api/updates/check", &j!({})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    e.check("check", &json(&res), &[]);
    e.check("assets after the check", &c.assets().await, &[]);
    walk_update_plans(&c, &mut e, "against GitHub").await;

    let pdf = c.id_of("skill", "pdf").await;
    let res = c.post("/api/update-plans", &j!({"assetId": pdf})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let plan = json(&res);
    assert!(
        !plan["update"]["folder"]["overwrittenLocal"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{plan}"
    );
    e.check("update plan", &plan, &[]);
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    e.check("applied update", &done, &[]);
    let list = json(&c.get("/api/backups").await);
    e.check("backups", &list, &[]);
    let res = c
        .post_empty(&format!(
            "/api/backups/{}/restore-plan",
            done["backupId"].as_str().unwrap()
        ))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let restore = json(&res);
    e.check("restore plan of an update", &restore, &[]);
    let res = c.apply(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let restored = json(&res);
    e.check("applied restore of an update", &restored, &[]);
    let res = c
        .post_empty(&format!(
            "/api/backups/{}/restore-plan",
            restored["backupId"].as_str().unwrap()
        ))
        .await;
    e.check("restore of a restore of an update", &json(&res), &[]);

    // The rate limit, last (nothing asks GitHub after it).
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    gh.set(
        &tree_path("q/gone", "HEAD"),
        Answer::status(403)
            .header("x-ratelimit-remaining", "0")
            .header("x-ratelimit-reset", reset.to_string()),
    );
    let gone = c.id_of("skill", "gone").await;
    let res = c
        .post("/api/updates/check", &j!({"assetIds": [gone]}))
        .await;
    e.check("rate limited check", &json(&res), &[]);
    e.check("assets at the rate limit", &c.assets().await, &[]);
    let res = c.post("/api/update-plans", &j!({"assetId": pdf})).await;
    assert_eq!(res.status, 429, "{}", res.text());
    e.check("rate limited plan", &json(&res), &[]);

    e.assert_clean();
    for code in ["not_found", "rate_limited"] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
    assert!(e.sentences > 30, "{} sentences", e.sentences);
}

/// A check of everything, the list after it and the update plan of `id`,
/// walked as `what`; the plan's answer.
async fn walk_git_state(c: &Client, e: &mut English, id: &str, what: &str) -> Value {
    let res = c.post("/api/updates/check", &j!({})).await;
    assert_eq!(res.status, 200, "{what}: {}", res.text());
    e.check(&format!("{what}: check"), &json(&res), &[]);
    e.check(&format!("{what}: assets"), &c.assets().await, &[]);
    let res = c.post("/api/update-plans", &j!({"assetId": id})).await;
    let v = json(&res);
    e.check(&format!("{what}: update plan"), &v, &[]);
    v
}

/// The updates by git: the states a check finds and the refusals of the
/// plan (up to date, uncommitted changes, another git running, histories
/// that diverged, a detached `HEAD`, no upstream, a remote that cannot be
/// reached), the plan and what stops its application (stale, another git
/// running, a file git would overwrite), the fast-forward, its backup, the
/// undo's refusals (uncommitted changes, commits after it), the undo, and
/// putting the update back.
#[tokio::test]
async fn git_updates_read_in_english() {
    let Some(g) = GitHome::new("english-") else {
        return;
    };
    let r = g.repos();
    let from = g.head(&r.work);
    let srv = start_with_home(LONG, g.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();
    let a = c.id_of("skill", "a").await;

    let v = walk_git_state(&c, &mut e, &a, "up to date").await;
    assert_eq!(v["error"], "not_updatable", "{v}");
    let to = g.upstream(&r, "skills/a/more.md", "theirs\n");

    fs::write(r.work.join("skills/b/SKILL.md"), "changed").unwrap();
    let v = walk_git_state(&c, &mut e, &a, "uncommitted changes").await;
    assert_eq!(v["error"], "git_dirty", "{v}");
    g.git(&r.work, &["checkout", "-q", "--", "skills/b/SKILL.md"]);
    let lock = r.work.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let v = walk_git_state(&c, &mut e, &a, "another git running").await;
    assert_eq!(v["error"], "git_locked", "{v}");
    fs::remove_file(&lock).unwrap();
    g.commit(&r.work, "skills/a/local.md", "mine\n");
    let v = walk_git_state(&c, &mut e, &a, "diverged").await;
    assert_eq!(v["error"], "git_diverged", "{v}");
    g.git(&r.work, &["reset", "-q", "--hard", &from]);
    g.git(&r.work, &["checkout", "-q", "--detach"]);
    walk_git_state(&c, &mut e, &a, "detached").await;
    g.git(&r.work, &["checkout", "-q", "main"]);
    g.git(&r.work, &["branch", "-q", "--unset-upstream", "main"]);
    let v = walk_git_state(&c, &mut e, &a, "no upstream").await;
    assert_eq!(v["error"], "git_no_upstream", "{v}");
    g.git(
        &r.work,
        &["branch", "-q", "--set-upstream-to=origin/main", "main"],
    );
    // A port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = format!("http://127.0.0.1:{port}/x.git");
    g.git(&r.work, &["remote", "set-url", "origin", &url]);
    let v = walk_git_state(&c, &mut e, &a, "unreachable").await;
    assert_eq!(v["error"], "fetch_failed", "{v}");
    g.git(
        &r.work,
        &["remote", "set-url", "origin", r.up.to_str().unwrap()],
    );

    // Outdated: the plan, and what stops its application.
    let plan = walk_git_state(&c, &mut e, &a, "outdated").await;
    assert_eq!(plan["kind"], "update", "{plan}");
    fs::write(r.work.join("skills/a/SKILL.md"), "changed").unwrap();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 409, "{}", res.text());
    e.check("stale fast-forward", &json(&res), &[]);
    g.git(&r.work, &["checkout", "-q", "--", "skills/a/SKILL.md"]);
    let res = c.post("/api/update-plans", &j!({"assetId": a})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    fs::write(&lock, "").unwrap();
    let res = c.apply(&json(&res)).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("fast-forward with another git running", &json(&res), &[]);
    fs::remove_file(&lock).unwrap();
    fs::write(r.work.join(".git/info/exclude"), "more.md\n").unwrap();
    fs::write(r.work.join("skills/a/more.md"), "mine\n").unwrap();
    let res = c.post("/api/update-plans", &j!({"assetId": a})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let plan = json(&res);
    e.check("plan with a file in the way", &plan, &[]);
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 502, "{}", res.text());
    let v = json(&res);
    e.check("fast-forward that git stops", &v, &[]);
    names_the_backup(&mut e, "fast-forward that git stops", &v);
    fs::remove_file(r.work.join("skills/a/more.md")).unwrap();

    // The update, its backup, what stops its undo, the undo.
    let res = c.post("/api/update-plans", &j!({"assetId": a})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let res = c.apply(&json(&res)).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    e.check("applied fast-forward", &done, &[]);
    assert_eq!(g.head(&r.work), to);
    e.check("assets after the update", &c.assets().await, &[]);
    e.check("backups", &json(&c.get("/api/backups").await), &[]);
    let update = done["backupId"].as_str().unwrap().to_string();
    let restore = format!("/api/backups/{update}/restore-plan");
    fs::write(r.work.join("skills/a/more.md"), "edited\n").unwrap();
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("undo with uncommitted changes", &json(&res), &[]);
    g.git(&r.work, &["checkout", "-q", "--", "skills/a/more.md"]);
    g.commit(&r.work, "skills/a/later.md", "later\n");
    walk_git_state(&c, &mut e, &a, "ahead").await;
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("undo after more commits", &json(&res), &[]);
    g.git(&r.work, &["reset", "-q", "--hard", &to]);
    // Another branch, another git running, files git only sees as touched.
    g.git(&r.work, &["checkout", "-q", "-b", "side"]);
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("undo on another branch", &json(&res), &[]);
    g.git(&r.work, &["checkout", "-q", "main"]);
    fs::write(&lock, "").unwrap();
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("undo with another git running", &json(&res), &[]);
    fs::remove_file(&lock).unwrap();
    let more = r.work.join("skills/a/more.md");
    let theirs = fs::read_to_string(&more).unwrap();
    fs::write(&more, &theirs).unwrap();
    // git compares times in whole seconds: a time of its own.
    let file = fs::OpenOptions::new().write(true).open(&more).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(60))
        .unwrap();
    drop(file);
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    let v = json(&res);
    e.check("undo of a touched file", &v, &[]);
    assert_eq!(v["paths"], j!(["skills/a/more.md"]), "{v}");
    g.git(&r.work, &["status", "--porcelain"]);
    // The undo planned, then a change of the person's that git stops at.
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let early = json(&res);
    fs::write(&more, "edited after the plan\n").unwrap();
    let res = c.apply(&early).await;
    assert_eq!(res.status, 502, "{}", res.text());
    let v = json(&res);
    e.check("undo that git stops", &v, &[]);
    names_the_backup(&mut e, "undo that git stops", &v);
    fs::write(&more, &theirs).unwrap();
    g.git(&r.work, &["status", "--porcelain"]);
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let undo = json(&res);
    e.check("undo plan", &undo, &[]);
    let res = c.apply(&undo).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let undone = json(&res);
    e.check("applied undo", &undone, &[]);
    assert_eq!(g.head(&r.work), from);
    e.check("assets after the undo", &c.assets().await, &[]);

    // Putting the update back (not on uncommitted changes), and nothing
    // left to undo.
    e.check(
        "backups after the undo",
        &json(&c.get("/api/backups").await),
        &[],
    );
    let redo = format!(
        "/api/backups/{}/restore-plan",
        undone["backupId"].as_str().unwrap()
    );
    fs::write(r.work.join("skills/b/SKILL.md"), "changed").unwrap();
    let res = c.post_empty(&redo).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("putting back on uncommitted changes", &json(&res), &[]);
    g.git(&r.work, &["checkout", "-q", "--", "skills/b/SKILL.md"]);
    let res = c.post_empty(&redo).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let again = json(&res);
    e.check("plan that puts the update back", &again, &[]);
    let res = c.post_empty(&restore).await;
    assert_eq!(res.status, 422, "{}", res.text());
    e.check("undo with nothing to restore", &json(&res), &[]);
    let res = c.apply(&again).await;
    assert_eq!(res.status, 200, "{}", res.text());
    e.check("applied putting back", &json(&res), &[]);
    assert_eq!(g.head(&r.work), to);

    e.assert_clean();
    for code in [
        "not_updatable",
        "git_dirty",
        "git_locked",
        "git_diverged",
        "git_no_upstream",
        "fetch_failed",
        "stale",
        "cli_failed",
        "not_restorable",
        "unsupported",
    ] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
    assert!(e.sentences > 60, "{} sentences", e.sentences);
}

/// The updates of plugins by their official CLIs (stand-ins whose answers
/// the plugins' names choose): the list and a check, every update plan
/// (a directory marketplace's plugin refused among them), every answer of
/// the CLIs (updated, up to date, skipped, an approval asked for, a
/// failure, no answer, answers the records do not bear out, changes to
/// other records or to `enabledPlugins`, copies cleared), a file left in
/// `~/.acm/run`, a record changed after the plan, another program under the
/// CLI's name, the backups and their refused restore plans, and the list
/// and the plans without the CLI.
#[tokio::test]
async fn plugin_updates_read_in_english() {
    let h = PluginHome::new("english-", cli_stub::install);
    let srv = start_with_home(LONG, h.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();

    e.check("plugins before a check", &c.assets().await, &[]);
    let res = c.post("/api/updates/check", &j!({})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    e.check("check of the plugins", &json(&res), &[]);
    e.check("plugins after the check", &c.assets().await, &[]);
    walk_update_plans(&c, &mut e, "plugins").await;

    let plan_of = async |name: &str| -> Value {
        let id = c.id_of("plugin", name).await;
        let res = c.post("/api/update-plans", &j!({"assetId": id})).await;
        assert_eq!(res.status, 200, "{name}: {}", res.text());
        json(&res)
    };
    // Every answer (`extra` last: it changes every other record).
    for name in [
        "demo",
        "uptodate",
        "skipped",
        "shown",
        "failed",
        "nojson",
        "liar",
        "enabled",
        "cplug",
        "uptodate-c",
        "failed-c",
        "broken-c",
        "enabled-c",
        "purge-c",
        "leaves",
        "extra",
    ] {
        let plan = plan_of(name).await;
        e.check(&format!("update plan of {name}"), &plan, &[]);
        let res = c.apply(&plan).await;
        let v = json(&res);
        e.check(&format!("update of {name}"), &v, &[]);
        if res.status != 200 {
            names_the_backup(&mut e, name, &v);
        }
        if name == "leaves" {
            // Not again until `~/.acm/run` is empty.
            let res = c.apply(&plan_of("cplug").await).await;
            assert_eq!(res.status, 422, "{}", res.text());
            e.check("a file left in the run folder", &json(&res), &[]);
            fs::remove_file(h.paths.run_dir().join("left-behind.txt")).unwrap();
        }
    }

    // A record changed after the plan, another program under the name.
    let plan = plan_of("cplug").await;
    let manifest = h.h(".copilot/installed-plugins/cmarket/cplug/plugin.json");
    fs::write(&manifest, r#"{"name":"cplug","version":"9.0.0"}"#).unwrap();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 409, "{}", res.text());
    e.check("a record changed after the plan", &json(&res), &[]);
    let plan = plan_of("demo").await;
    let pkg = h.stub.join("node_modules/stub");
    fs::copy(pkg.join("claude.js"), pkg.join("other.js")).unwrap();
    let shim = fs::read_to_string(h.stub.join("claude.cmd")).unwrap();
    fs::write(
        h.stub.join("claude.cmd"),
        shim.replace("stub\\claude.js", "stub\\other.js"),
    )
    .unwrap();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 409, "{}", res.text());
    e.check("another program under the CLI's name", &json(&res), &[]);
    fs::write(h.stub.join("claude.cmd"), shim).unwrap();

    // The backups, and their restore plans (refused).
    let list = json(&c.get("/api/backups").await);
    e.check("backups of CLI updates", &list, &[]);
    let backups = list["backups"].as_array().unwrap();
    assert!(backups.len() >= 10, "{list}");
    for b in backups {
        let id = b["id"].as_str().unwrap();
        let res = c
            .post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await;
        assert_eq!(res.status, 422, "{id}: {}", res.text());
        e.check(&format!("restore plan of {id}"), &json(&res), &[]);
    }

    // Without the CLI (another server on the same home).
    let srv = start_with_home(LONG, h.paths.clone().with_cli_path("")).await;
    let c = Client::new(&srv).await;
    e.check("plugins without the CLI", &c.assets().await, &[]);
    walk_update_plans(&c, &mut e, "without the CLI").await;

    e.assert_clean();
    for code in [
        "cli_refused_command",
        "cli_failed",
        "cli_unexpected",
        "not_updatable",
        "not_restorable",
        "stale",
    ] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
    assert!(e.sentences > 60, "{} sentences", e.sentences);
}

/// Every row of the marketplaces, as the listing has it now.
async fn market_rows(c: &Client, e: &mut English, what: &str) -> Vec<(String, Value)> {
    let res = c.get("/api/market").await;
    assert_eq!(res.status, 200, "{}", res.text());
    let market = json(&res);
    e.check(&format!("{what}: market"), &market, &[]);
    let mut rows = Vec::new();
    for s in market["sources"].as_array().unwrap() {
        let harness = match s["id"].as_str().unwrap() {
            "claude-plugins" => "claude",
            "copilot-plugins" => "copilot",
            "codex-plugins" => "codex",
            _ => continue,
        };
        for r in s["markets"].as_array().into_iter().flatten() {
            rows.push((harness.to_string(), r.clone()));
        }
    }
    rows
}

/// One marketplace's plan or its refusal, walked.
async fn market_walk(c: &Client, e: &mut English, body: Value) -> (u16, Value) {
    let res = c.post("/api/market/plans", &body).await;
    let v = json(&res);
    e.check(&format!("market plan of {body}"), &v, &[]);
    (res.status, v)
}

/// Applies a marketplace's plan and walks its answer.
async fn market_apply(c: &Client, e: &mut English, what: &str, plan: &Value) {
    let res = c.apply(plan).await;
    let v = json(&res);
    e.check(what, &v, &[]);
    if res.status != 200 && v["error"] != "stale" {
        names_the_backup(e, what, &v);
    }
}

#[tokio::test]
async fn marketplaces_read_in_english() {
    let h = PluginHome::new("english-", cli_stub::install);
    // A row of every kind: declared only, from npm, of a kind acm does not
    // know, and one only Copilot's CLI knows.
    let file = h.paths.claude_settings();
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings["extraKnownMarketplaces"]["declared"] =
        j!({"source": {"source": "github", "repo": "owner/declared"}});
    fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    let file = h.paths.copilot_settings();
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings["extraKnownMarketplaces"]["from-npm"] =
        j!({"source": {"source": "npm", "package": "some-package"}});
    settings["extraKnownMarketplaces"]["odd"] = j!({"source": {"source": "odd"}});
    fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    w(
        &h.home,
        ".codex/config.toml",
        "[marketplaces.\"has.dot\"]\nsource_type = \"git\"\nsource = \"https://example.com/x.git\"\n",
    );
    fs::create_dir_all(h.paths.copilot_config().parent().unwrap()).unwrap();
    fs::write(
        h.paths.copilot_config(),
        r#"{"marketplaces":{"old-market":{"source":"github","repo":"owner/old-market"}}}"#,
    )
    .unwrap();

    let srv = start_with_home(LONG, h.paths.clone()).await;
    let c = Client::new(&srv).await;
    let mut e = English::default();

    // Before Copilot was asked: what each row's removal says.
    for (harness, r) in market_rows(&c, &mut e, "before").await {
        let body = j!({"harness": harness, "action": "remove", "marketplaceId": r["id"]});
        market_walk(&c, &mut e, body).await;
    }

    // Additions refused, for what was typed and for what is there.
    let long = "x".repeat(5000);
    let manifests = [
        ".claude-plugin/marketplace.json",
        ".github/plugin/marketplace.json",
        ".agents/plugins/marketplace.json",
    ];
    let folder = |name: &str, body: Option<Value>| -> String {
        let dir = h.h(&format!("sources/{name}"));
        fs::create_dir_all(&dir).unwrap();
        if let Some(body) = body {
            for m in manifests {
                w(&dir, m, &body.to_string());
            }
        }
        dir.to_string_lossy().into_owned()
    };
    let named = |name: &str| Some(j!({"name": name, "owner": {"name": "o"}, "plugins": []}));
    let typed = [
        String::new(),
        long,
        "a\u{7}b".to_string(),
        "-x".to_string(),
        "file:///C:/x".to_string(),
        "http://example.com/x".to_string(),
        "git@example.com:o/r".to_string(),
        "ssh://example.com/o/r".to_string(),
        "ftp://example.com/x".to_string(),
        "./relative".to_string(),
        "~/somewhere".to_string(),
        "what is this".to_string(),
        "o/r#main".to_string(),
        "https://user:SECRET@example.com/x".to_string(),
        "https://example.com/x#part".to_string(),
        "https://example.com/../x".to_string(),
        "https://".to_string(),
        r"\\server\share".to_string(),
        r"\\?\C:\x".to_string(),
        r"C:\x\..\y".to_string(),
        h.h("not-there").to_string_lossy().into_owned(),
        folder("no-manifest", None),
        folder("no-name", Some(j!({"plugins": []}))),
        folder("no-plugins", Some(j!({"name": "x"}))),
        folder("bad-name", named("has space")),
        folder("dotted", named("has.dot2")),
        folder("reserved", named("awesome-copilot")),
        folder("official", named("claude-plugins-official")),
        folder("taken-c", named("market")),
        folder("taken-g", named("cmarket")),
    ];
    for harness in ["claude", "copilot", "codex"] {
        for source in &typed {
            let body = j!({"harness": harness, "action": "add", "source": source});
            let (_, v) = market_walk(&c, &mut e, body).await;
            assert!(!v.to_string().contains("SECRET"), "{v}");
        }
        for body in [
            j!({"harness": harness, "action": "add", "source": "o/r", "gitRef": "-x"}),
            j!({"harness": harness, "action": "add", "source": "o/r", "gitRef": "main"}),
            j!({"harness": harness, "action": "add", "source": folder("plain", named("plain")), "gitRef": "main"}),
            j!({"harness": harness, "action": "add", "source": "https://example.com/marketplace.json"}),
            j!({"harness": harness, "action": "remove", "marketplaceId": "0123456789abcdef"}),
            j!({"harness": harness, "action": "list"}),
            j!({"harness": harness, "action": "add"}),
        ] {
            market_walk(&c, &mut e, body).await;
        }
    }
    market_walk(
        &c,
        &mut e,
        j!({"harness": "opencode", "action": "add", "source": "o/r"}),
    )
    .await;

    // Applications that work, say it was there, fail, or do something else.
    // The first word of the repository's name drives the stand-in.
    for harness in ["claude", "copilot", "codex"] {
        for word in [
            "ok", "already", "invalid", "notconf", "perm", "unknown", "extra", "noop", "deps",
            "team", "oldjson",
        ] {
            // A name Copilot's list answers in words would fail the whole
            // list: it comes last, on its own.
            if harness == "copilot" && word == "oldjson" {
                continue;
            }
            let source = format!("acme/{word}-{harness}");
            let body = j!({"harness": harness, "action": "add", "source": source});
            let (status, plan) = market_walk(&c, &mut e, body).await;
            if status == 200 {
                market_apply(&c, &mut e, &format!("add {source}"), &plan).await;
            }
        }
    }

    // A plan overtaken by a change, and a wrong approval.
    let body = j!({"harness": "claude", "action": "add", "source": folder("late", named("late"))});
    let (_, plan) = market_walk(&c, &mut e, body.clone()).await;
    let res = c
        .post(
            &format!("/api/plans/{}/apply", plan["id"].as_str().unwrap()),
            &j!({"digest": "0".repeat(64)}),
        )
        .await;
    e.check("a wrong approval", &json(&res), &[]);
    // That plan is used up.
    let (_, plan) = market_walk(&c, &mut e, body).await;
    // The name is registered by someone else meanwhile.
    let file = h.paths.claude_known_marketplaces();
    let mut known: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    known["late"] = j!({"source": {"source": "github", "repo": "o/late"},
        "installLocation": h.h(".claude/plugins/marketplaces/late")});
    fs::write(&file, serde_json::to_vec_pretty(&known).unwrap()).unwrap();
    market_apply(&c, &mut e, "a stale addition", &plan).await;

    // Copilot's list: held, laid over the rows, and their removals.
    let list = j!({"harness": "copilot", "action": "list"});
    let (status, plan) = market_walk(&c, &mut e, list.clone()).await;
    assert_eq!(status, 200, "{plan}");
    market_apply(&c, &mut e, "Copilot's list", &plan).await;
    let rows = market_rows(&c, &mut e, "with the list").await;
    assert!(
        rows.iter().any(|(_, r)| r["layer"] == "cliOnly"),
        "{rows:?}"
    );
    let mut removals = Vec::new();
    for (harness, r) in rows {
        let body = j!({"harness": harness, "action": "remove", "marketplaceId": r["id"]});
        let (status, _) = market_walk(&c, &mut e, body.clone()).await;
        if status == 200 {
            removals.push(body);
        }
    }
    // Each removal planned anew: the one before it changed the files.
    for body in removals {
        let (status, plan) = market_walk(&c, &mut e, body.clone()).await;
        if status == 200 {
            market_apply(&c, &mut e, &format!("{body}"), &plan).await;
        }
    }

    // A list Copilot answers in words.
    let file = h.paths.copilot_settings();
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings["extraKnownMarketplaces"]["oldjson-x"] =
        j!({"source": {"source": "github", "repo": "owner/x"}});
    fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    let (_, plan) = market_walk(&c, &mut e, list.clone()).await;
    market_apply(&c, &mut e, "a list in words", &plan).await;
    market_rows(&c, &mut e, "with the failed list").await;

    let backups = json(&c.get("/api/backups").await);
    e.check("backups of marketplaces", &backups, &[]);
    for b in backups["backups"].as_array().unwrap() {
        let id = b["id"].as_str().unwrap();
        let res = c
            .post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await;
        assert_eq!(res.status, 422, "{id}: {}", res.text());
        e.check(&format!("restore plan of {id}"), &json(&res), &[]);
    }

    // Without the CLIs (another server on the same home).
    let srv = start_with_home(LONG, h.paths.clone().with_cli_path("")).await;
    let c = Client::new(&srv).await;
    for (harness, r) in market_rows(&c, &mut e, "without the CLIs").await {
        let body = j!({"harness": harness, "action": "remove", "marketplaceId": r["id"]});
        market_walk(&c, &mut e, body).await;
    }
    for harness in ["claude", "copilot", "codex"] {
        let body = j!({"harness": harness, "action": "add", "source": "o/r"});
        market_walk(&c, &mut e, body).await;
    }
    market_walk(&c, &mut e, list).await;

    e.assert_clean();
    for code in [
        "market_source_invalid",
        "market_ref_invalid",
        "market_name_invalid",
        "market_reserved",
        "market_exists",
        "market_not_found",
        "market_not_removable",
        "market_has_plugins",
        "cli_not_found",
        "cli_failed",
        "cli_unexpected",
        "unsupported",
        "not_restorable",
        "stale",
        "bad_request",
    ] {
        assert!(e.codes.contains(code), "{code} not seen: {:?}", e.codes);
    }
    assert!(e.sentences > 200, "{} sentences", e.sentences);
}
