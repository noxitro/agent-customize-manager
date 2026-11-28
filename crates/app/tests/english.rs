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
//!   and the pages and plain-text answers with `Accept-Language: en`.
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
use acm_core::paths::Paths;
use acm_core::text::has_japanese;
use acm_core::write::engine::{Hooks, Snap};
use common::{RELAUNCH_SECRET, json, login, send, start_with_home};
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
        let bytes = serde_json::to_vec(body).unwrap();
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
