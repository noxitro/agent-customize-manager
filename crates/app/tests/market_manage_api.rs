//! Managing the marketplaces over HTTP (stage M): the listing's `markets`,
//! `add` and `cliList`, `POST /api/market/plans` (add, remove and Copilot's
//! list), their application by `POST /api/plans/{id}/apply`, the codes and
//! statuses of every refusal, the backups acm does not restore, how long the
//! answer of Copilot's list is held and what lets it go, and a client that
//! hangs up during an application.
//!
//! The homes are fake ones in temporary folders, the CLIs the stand-ins of
//! `crates/core/tests/cli_stub`, and the server may reach no host
//! (`Policy::deny_all`). Nothing here reads the real profile or starts a
//! real CLI.

#[path = "../../core/tests/cli_stub/mod.rs"]
mod cli_stub;
mod common;

use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use acm_app::rawhttp::{Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::market::catalogs::row_id;
use acm_core::market::net::Policy;
use acm_core::model::HarnessId;
use acm_core::paths::Paths;
use common::{PluginHome, RELAUNCH_SECRET, json, login, send, start_with_home};
use serde_json::{Value, json as j};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

const LONG: Duration = Duration::from_secs(600);

/// The three harnesses whose marketplaces acm manages, with their sources.
const HARNESSES: [(&str, &str, HarnessId); 3] = [
    ("claude", "claude-plugins", HarnessId::Claude),
    ("copilot", "copilot-plugins", HarnessId::Copilot),
    ("codex", "codex-plugins", HarnessId::Codex),
];

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A fake home whose `claude`, `copilot` and `codex` are the stand-ins.
struct Home {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
    stub: PathBuf,
}

fn home() -> Home {
    let tmp = tempfile::Builder::new()
        .prefix("market_api-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let stub = tmp.path().join("stub-bin");
    let path = cli_stub::install(&stub);
    Home {
        paths: Paths::from_home(&home).with_cli_path(path),
        home,
        stub,
        _tmp: tmp,
    }
}

impl Home {
    /// A marketplace in a folder, with one plugin, where `harness` keeps its
    /// manifest.
    fn folder(&self, harness: &str, name: &str) -> String {
        let manifest = match harness {
            "claude" => ".claude-plugin/marketplace.json",
            "copilot" => ".github/plugin/marketplace.json",
            _ => ".agents/plugins/marketplace.json",
        };
        let dir = self.home.join("sources").join(harness).join(name);
        write(
            &dir.join(manifest),
            &j!({"name": name, "owner": {"name": "o"},
                 "plugins": [{"name": "alpha", "source": "./alpha"}]})
            .to_string(),
        );
        dir.to_string_lossy().into_owned()
    }

    /// How many times a stand-in was started.
    fn calls(&self) -> usize {
        calls(&self.stub)
    }
}

fn calls(stub: &Path) -> usize {
    fs::read_to_string(stub.join("node_modules/stub/calls.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Makes the stand-in `cli` wait `ms` milliseconds before it does anything.
fn slow(stub: &Path, cli: &str, ms: u64) {
    let pkg = stub.join("node_modules/stub");
    fs::rename(
        pkg.join(format!("{cli}.js")),
        pkg.join(format!("{cli}-now.js")),
    )
    .unwrap();
    fs::write(
        pkg.join(format!("{cli}.js")),
        format!("'use strict';\nsetTimeout(() => require('./{cli}-now.js'), {ms});\n"),
    )
    .unwrap();
}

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

    /// A POST without a body, as the screen sends the routes that read
    /// none. A body nobody reads would be left unread when the server closes
    /// the connection, which resets it on Windows (os error 10053).
    async fn post_empty(&self, path: &str) -> Response {
        self.post_bytes(path, Vec::new()).await
    }

    async fn market(&self) -> Value {
        let res = self.get("/api/market").await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)
    }

    async fn market_plan_of(&self, body: &Value) -> Response {
        self.post("/api/market/plans", body).await
    }

    /// A marketplace's plan that is made.
    async fn market_plan(&self, body: Value) -> Value {
        let res = self.market_plan_of(&body).await;
        assert_eq!(res.status, 200, "{body}: {}", res.text());
        let plan = json(&res);
        assert_eq!(plan["kind"], "market", "{plan}");
        assert_eq!(plan["market"]["action"], body["action"], "{plan}");
        assert_eq!(plan["market"]["harness"], body["harness"], "{plan}");
        plan
    }

    /// A marketplace's plan that is refused with `status` and `code`.
    async fn refused(&self, body: Value, status: u16, code: &str) -> Value {
        let res = self.market_plan_of(&body).await;
        assert_eq!(res.status, status, "{body}: {}", res.text());
        let v = json(&res);
        assert_eq!(v["error"], code, "{body}: {v}");
        assert!(!v["lines"].as_array().unwrap().is_empty(), "{v}");
        v
    }

    async fn apply(&self, plan: &Value) -> Response {
        let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
        self.post(&path, &j!({"digest": plan["digest"]})).await
    }

    /// An application that works.
    async fn applied(&self, plan: &Value) -> Value {
        let res = self.apply(plan).await;
        assert_eq!(res.status, 200, "{plan}: {}", res.text());
        json(&res)
    }

    async fn backups(&self) -> Vec<Value> {
        let res = self.get("/api/backups").await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)["backups"].as_array().unwrap().clone()
    }

    /// Asks Copilot for its list (a plan, applied).
    async fn ask_copilot(&self) -> Value {
        let plan = self
            .market_plan(j!({"harness": "copilot", "action": "list"}))
            .await;
        let done = self.applied(&plan).await;
        assert_eq!(done["outcome"]["kind"], "listed", "{done}");
        done
    }
}

async fn serve(paths: &Paths) -> (RunningServer, Client) {
    let srv = start_with_home(LONG, paths.clone()).await;
    let c = Client::new(&srv).await;
    (srv, c)
}

fn source<'v>(market: &'v Value, id: &str) -> &'v Value {
    market["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("source {id}"))
}

fn row<'v>(market: &'v Value, source_id: &str, name: &str) -> Option<&'v Value> {
    source(market, source_id)["markets"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["name"] == name))
}

/// Copilot's list is held: the source says when it was asked.
fn listed(market: &Value) -> Option<&Value> {
    source(market, "copilot-plugins").get("cliList")
}

/// Every backup of a marketplace is listed as one acm does not restore, and
/// a restore plan of it is refused.
async fn not_restorable(c: &Client, b: &Value) {
    assert_eq!(b["kind"], "market", "{b}");
    assert_eq!(b["restorable"], false, "{b}");
    assert!(
        !b["reason"]["en"].as_str().unwrap_or_default().is_empty(),
        "{b}"
    );
    assert_eq!(b["files"], j!([]), "{b}");
    let id = b["id"].as_str().unwrap();
    let res = c
        .post_empty(&format!("/api/backups/{id}/restore-plan"))
        .await;
    assert_eq!(res.status, 422, "{}", res.text());
    assert_eq!(json(&res)["error"], "not_restorable", "{}", res.text());
}

/// The whole way of each harness: the listing says what can be added, the
/// plan starts nothing, the application adds the marketplace and answers
/// with its row's id, that id removes it again, the listing held for the
/// details is let go, and the backups are not restored.
#[tokio::test]
async fn adding_and_removing_through_the_routes() {
    let h = home();
    let (_srv, c) = serve(&h.paths).await;

    let market = c.market().await;
    for (harness, id, _) in HARNESSES {
        let s = source(&market, id);
        assert_eq!(s["add"]["can"], true, "{s}");
        let forms = if harness == "claude" {
            j!(["ownerRepo", "https", "folder", "jsonFile"])
        } else {
            j!(["ownerRepo", "https", "folder"])
        };
        assert_eq!(s["add"]["forms"], forms, "{s}");
        assert!(s["add"].get("reason").is_none() && s["add"].get("manual").is_none());
        assert!(s["cli"]["resolved"].is_string(), "{s}");
        assert!(s.get("cliList").is_none(), "{s}");
    }
    for s in market["sources"].as_array().unwrap() {
        let plugins = HARNESSES.iter().any(|(_, id, _)| s["id"] == *id);
        assert_eq!(s.get("add").is_some(), plugins, "{s}");
    }
    assert_eq!(h.calls(), 0, "the listing started a CLI");

    for (harness, source_id, id) in HARNESSES {
        let name = format!("tools-{harness}");
        let dir = h.folder(harness, &name);
        let before = h.calls();
        let plan = c
            .market_plan(j!({"harness": harness, "action": "add", "source": dir}))
            .await;
        assert!(!plan["commands"].as_array().unwrap().is_empty(), "{plan}");
        assert!(plan["files"].as_array().is_none_or(Vec::is_empty), "{plan}");
        assert_eq!(h.calls(), before, "planning started a CLI");

        let done = c.applied(&plan).await;
        assert_eq!(done["outcome"]["kind"], "added", "{done}");
        assert_eq!(done["outcome"]["name"], name.as_str(), "{done}");
        assert!(h.calls() > before);
        let added = done["outcome"]["marketplaceId"].as_str().unwrap();
        assert_eq!(added, row_id(id, &name), "{done}");

        let market = c.market().await;
        let r = row(&market, source_id, &name).unwrap_or_else(|| panic!("{harness}: {market}"));
        assert_eq!(r["id"], added, "{r}");
        assert_eq!(r["removable"], true, "{r}");
        let item = market["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["marketplaceId"] == added)
            .unwrap_or_else(|| panic!("{harness}: no listing of {name}: {market}"))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let detail = format!("/api/market/items/{item}");
        assert_eq!(c.get(&detail).await.status, 200);

        // The row's id of the answer removes it.
        let before = h.calls();
        let plan = c
            .market_plan(j!({"harness": harness, "action": "remove", "marketplaceId": added}))
            .await;
        assert_eq!(h.calls(), before, "planning started a CLI");
        let done = c.applied(&plan).await;
        assert_eq!(done["outcome"]["kind"], "removed", "{done}");
        assert_eq!(done["outcome"]["marketplaceId"], added, "{done}");
        let readd = &done["outcome"]["readd"];
        assert_eq!(readd["harness"], harness, "{done}");
        // The listing held for the details is from before the removal: it is
        // read again, without asking for the whole listing.
        let res = c.get(&detail).await;
        assert_eq!(res.status, 404, "{}", res.text());
        assert!(row(&c.market().await, source_id, &name).is_none());

        // What the answer gives to add it again makes a plan.
        c.market_plan(j!({"harness": harness, "action": "add", "source": readd["source"]}))
            .await;
    }

    let backups = c.backups().await;
    assert_eq!(backups.len(), 6, "{backups:?}");
    for b in &backups {
        assert_eq!(b["status"], "applied", "{b}");
        not_restorable(&c, b).await;
    }
}

/// Every refusal of a plan, with its code and status; none starts a CLI or
/// writes a backup.
#[tokio::test]
async fn refused_plans_have_their_codes_and_start_nothing() {
    let h = home();
    write(
        &h.paths.claude_known_marketplaces(),
        &j!({"taken": {"source": {"source": "github", "repo": "o/taken"},
             "installLocation": h.home.join(".claude/plugins/marketplaces/taken")}})
        .to_string(),
    );
    let (srv, c) = serve(&h.paths).await;
    let port = srv.port;

    // Behind the guard, like every route. No body: a refusal closes the
    // connection without reading one.
    let req = Request::new("POST", "/api/market/plans", port);
    assert_eq!(send(port, req).await.status, 401);
    let req = Request::new("POST", "/api/market/plans", port)
        .header("Cookie", c.cookie.clone())
        .header("Origin", "https://evil.example");
    assert_eq!(send(port, req).await.status, 403);
    assert_eq!(c.get("/api/market/plans").await.status, 405);

    for bad in [
        j!({}),
        j!({"action": "list"}),
        j!({"harness": "claude", "action": "update"}),
        j!({"harness": "claude", "action": "add"}),
        j!({"harness": "claude", "action": "remove"}),
        j!({"harness": "cursor", "action": "list"}),
    ] {
        c.refused(bad, 422, "bad_request").await;
    }
    c.refused(
        j!({"harness": "claude", "action": "list"}),
        422,
        "unsupported",
    )
    .await;
    c.refused(
        j!({"harness": "opencode", "action": "add", "source": "o/r"}),
        422,
        "unsupported",
    )
    .await;

    let add =
        |harness: &str, source: &str| j!({"harness": harness, "action": "add", "source": source});
    for harness in ["claude", "copilot", "codex"] {
        let v = c
            .refused(
                add(harness, "https://u:SECRET@h.example/x"),
                422,
                "market_source_invalid",
            )
            .await;
        assert!(!v.to_string().contains("SECRET"), "{v}");
        c.refused(add(harness, "file:///C:/x"), 422, "market_source_invalid")
            .await;
        c.refused(
            j!({"harness": harness, "action": "remove", "marketplaceId": "0123456789abcdef"}),
            404,
            "market_not_found",
        )
        .await;
    }
    let dotted = h.folder("codex", "has.dot");
    c.refused(add("codex", &dotted), 422, "market_name_invalid")
        .await;
    let reserved = h.folder("copilot", "awesome-copilot");
    c.refused(add("copilot", &reserved), 422, "market_reserved")
        .await;
    let taken = h.folder("claude", "taken");
    c.refused(add("claude", &taken), 422, "market_exists").await;
    c.refused(
        j!({"harness": "copilot", "action": "remove",
            "marketplaceId": row_id(HarnessId::Copilot, "awesome-copilot")}),
        422,
        "market_not_removable",
    )
    .await;

    // A settings file acm cannot check afterwards.
    write(&h.paths.claude_settings(), "{ // a comment\n}");
    c.refused(add("claude", "o/r"), 422, "parse").await;
    fs::remove_file(h.paths.claude_settings()).unwrap();

    // Without the CLIs: nothing is added, and the listing says why and what
    // to run instead.
    let (_srv2, none) = serve(&h.paths.clone().with_cli_path("")).await;
    for (harness, source_id, _) in HARNESSES {
        none.refused(add(harness, "o/r"), 422, "cli_not_found")
            .await;
        let market = none.market().await;
        let s = source(&market, source_id);
        assert_eq!(s["add"]["can"], false, "{s}");
        assert!(s["add"]["reason"]["en"].is_string(), "{s}");
        assert_eq!(
            s["add"]["manual"],
            format!("{harness} plugin marketplace add <source>"),
            "{s}"
        );
        assert!(s.get("cli").is_none(), "{s}");
        for r in s["markets"].as_array().into_iter().flatten() {
            assert!(r.get("removable").is_none(), "{r}");
        }
    }

    assert_eq!(h.calls(), 0, "a refusal started a CLI");
    assert!(c.backups().await.is_empty());
}

/// Copilot's list: asked by a plan, laid over its rows and its plans while
/// held, and let go by every application that ran Copilot's CLI (a switch,
/// an update, a marketplace), not by Claude Code's. A removal planned from
/// it is checked against the list the plan copied.
#[tokio::test]
async fn copilots_list_is_held_and_let_go() {
    let h = PluginHome::new("market_api-", cli_stub::install);
    // A registration only Copilot's CLI knows (acm never reads this file).
    write(
        &h.paths.copilot_config(),
        &j!({"marketplaces": {"old-market": {"source": "github", "repo": "owner/old-market"}}})
            .to_string(),
    );
    let (_srv, c) = serve(&h.paths).await;
    let old = row_id(HarnessId::Copilot, "old-market");
    let remove = j!({"harness": "copilot", "action": "remove", "marketplaceId": old});
    let folder = |harness: &str, name: &str| {
        let manifest = if harness == "claude" {
            ".claude-plugin/marketplace.json"
        } else {
            ".github/plugin/marketplace.json"
        };
        let dir = h.h(&format!("sources/{harness}/{name}"));
        write(
            &dir.join(manifest),
            &j!({"name": name, "owner": {"name": "o"}, "plugins": []}).to_string(),
        );
        j!({"harness": harness, "action": "add", "source": dir})
    };

    let market = c.market().await;
    assert!(listed(&market).is_none());
    assert!(row(&market, "copilot-plugins", "old-market").is_none());
    c.refused(remove.clone(), 404, "market_not_found").await;
    assert_eq!(h.calls(), 0);

    // The question is a plan: nothing starts until it is applied.
    let plan = c
        .market_plan(j!({"harness": "copilot", "action": "list"}))
        .await;
    assert_eq!(h.calls(), 0);
    let done = c.applied(&plan).await;
    assert_eq!(done["outcome"], j!({"kind": "listed"}), "{done}");
    assert_eq!(h.calls(), 1);

    let market = c.market().await;
    let info = listed(&market).expect("the held list");
    assert_eq!(info["ok"], true, "{info}");
    assert!(info["ranAt"].as_str().unwrap().ends_with('Z'), "{info}");
    let r = row(&market, "copilot-plugins", "old-market").expect("a row of the list");
    assert_eq!(r["layer"], "cliOnly", "{r}");
    assert_eq!(r["id"], old.as_str(), "{r}");
    assert_eq!(r["removable"], true, "{r}");
    assert_eq!(
        row(&market, "copilot-plugins", "cmarket").unwrap()["cliListed"],
        true
    );
    // The refresh lays it over too; reading starts nothing.
    let res = c.post_empty("/api/market/refresh").await;
    assert!(row(&json(&res), "copilot-plugins", "old-market").is_some());
    assert_eq!(h.calls(), 1);
    // A removal of the row only the list has, with its check.
    let plan = c.market_plan(remove.clone()).await;
    assert_eq!(plan["commands"].as_array().unwrap().len(), 2, "{plan}");
    assert_eq!(plan["commands"][1]["role"], "check", "{plan}");

    // Claude Code's CLI does not touch what Copilot listed.
    let claude = c.market_plan(folder("claude", "mine")).await;
    c.applied(&claude).await;
    assert!(listed(&c.market().await).is_some());

    // A switch by Copilot's CLI lets it go. The removal planned before it is
    // checked against the list it copied, not the one held now.
    let removal = c.market_plan(remove.clone()).await;
    let assets = json(&c.get("/api/assets").await);
    let plugin = assets["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "plugin" && a["name"] == "cplug")
        .unwrap()["id"]
        .clone();
    let res = c
        .post("/api/plans", &j!({"assetId": plugin, "enabled": false}))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let switch = json(&res);
    assert_eq!(switch["commands"].as_array().unwrap().len(), 1, "{switch}");
    c.applied(&switch).await;
    let market = c.market().await;
    assert!(listed(&market).is_none(), "{market}");
    assert!(row(&market, "copilot-plugins", "old-market").is_none());
    c.refused(remove.clone(), 404, "market_not_found").await;
    let done = c.applied(&removal).await;
    assert_eq!(done["outcome"]["kind"], "removed", "{done}");

    // An update of a Copilot plugin lets it go.
    c.ask_copilot().await;
    assert!(listed(&c.market().await).is_some());
    let res = c.post("/api/update-plans", &j!({"assetId": plugin})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    c.applied(&json(&res)).await;
    assert!(listed(&c.market().await).is_none());

    // So does an addition to Copilot.
    c.ask_copilot().await;
    assert!(listed(&c.market().await).is_some());
    let add = c.market_plan(folder("copilot", "more")).await;
    c.applied(&add).await;
    assert!(listed(&c.market().await).is_none());
}

/// A list that failed is held with why (no rows are laid over); the answer
/// is held for its time only.
#[tokio::test]
async fn a_failed_list_says_why_and_a_list_expires() {
    let h = home();
    write(
        &h.paths.copilot_settings(),
        &j!({"extraKnownMarketplaces":
             {"oldjson-x": {"source": {"source": "github", "repo": "owner/x"}}}})
        .to_string(),
    );
    let (_srv, c) = serve(&h.paths).await;
    let plan = c
        .market_plan(j!({"harness": "copilot", "action": "list"}))
        .await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 502, "{}", res.text());
    assert_eq!(json(&res)["error"], "cli_unexpected", "{}", res.text());
    let market = c.market().await;
    let info = listed(&market).expect("the failure is held");
    assert_eq!(info["ok"], false, "{info}");
    assert!(
        info["problem"]["en"].as_str().unwrap().contains("1.0.85"),
        "{info}"
    );
    let r = row(&market, "copilot-plugins", "oldjson-x").unwrap();
    assert!(r.get("cliListed").is_none(), "{r}");
    not_restorable(&c, &c.backups().await[0]).await;

    // Held for no time: the next reading has none, and a row only the list
    // had is not found.
    let h = home();
    write(
        &h.paths.copilot_config(),
        &j!({"marketplaces": {"old-market": {"source": "github", "repo": "owner/old-market"}}})
            .to_string(),
    );
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let srv = server::start_with_options(
        listener,
        RELAUNCH_SECRET.to_string(),
        LONG,
        h.paths.clone(),
        Policy::deny_all(),
        server::Options {
            copilot_list_ttl: Duration::ZERO,
            ..server::Options::default()
        },
    )
    .await
    .unwrap();
    let c = Client::new(&srv).await;
    c.ask_copilot().await;
    let market = c.market().await;
    assert!(listed(&market).is_none(), "{market}");
    assert!(row(&market, "copilot-plugins", "old-market").is_none());
    c.refused(
        j!({"harness": "copilot", "action": "remove",
            "marketplaceId": row_id(HarnessId::Copilot, "old-market")}),
        404,
        "market_not_found",
    )
    .await;
}

/// Copilot refuses a removal for plugins acm did not see: the answer names
/// them apart, with the command for the person.
#[tokio::test]
async fn a_refusal_for_plugins_names_them_and_the_command() {
    let h = home();
    let (_srv, c) = serve(&h.paths).await;
    let add = c
        .market_plan(j!({"harness": "copilot", "action": "add", "source": "acme/deps-tools"}))
        .await;
    assert!(
        add["market"]["network"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["host"] == "github.com"),
        "{add}"
    );
    c.applied(&add).await;
    let plan = c
        .market_plan(j!({"harness": "copilot", "action": "remove",
            "marketplaceId": row_id(HarnessId::Copilot, "deps-tools")}))
        .await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 502, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "market_has_plugins", "{v}");
    assert_eq!(v["plugins"], j!(["alpha", "beta"]), "{v}");
    assert_eq!(
        v["manual"], "copilot plugin marketplace remove --force deps-tools",
        "{v}"
    );
    assert!(
        v["cliOutput"].is_string() && v["backupDir"].is_string(),
        "{v}"
    );
    assert!(row(&c.market().await, "copilot-plugins", "deps-tools").is_some());
    // The two records may share a second, and their order is then not
    // decided: the failed one is found by the folder the failure names.
    let dir = v["backupDir"]
        .as_str()
        .unwrap()
        .trim_end_matches(['/', '\\']);
    let backups = c.backups().await;
    let failed = backups
        .iter()
        .find(|b| dir.ends_with(b["id"].as_str().unwrap()))
        .unwrap_or_else(|| panic!("{dir}: {backups:?}"));
    assert_eq!(failed["status"], "failed", "{backups:?}");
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

/// Sends the approval of `plan` and hangs up once its backup is there (made
/// right before the CLI starts).
async fn apply_and_leave(c: &Client, paths: &Paths, plan: &Value) {
    let count = || fs::read_dir(paths.backups_dir()).map_or(0, |d| d.count());
    let before = count();
    let body = serde_json::to_vec(&j!({"digest": plan["digest"]})).unwrap();
    let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    let mut sock = raw_post(c, &path, &body).await;
    wait_until("the backup", || count() > before).await;
    sock.shutdown().await.unwrap();
    drop(sock);
}

async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < deadline, "no {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A client that hangs up during an application does not cut it short: the
/// marketplace is added and recorded, and the answer of a list is held.
#[tokio::test]
async fn a_client_that_hangs_up_does_not_cut_a_marketplace_short() {
    let h = home();
    slow(&h.stub, "claude", 2_000);
    slow(&h.stub, "copilot", 2_000);
    let (_srv, c) = serve(&h.paths).await;

    let dir = h.folder("claude", "slow-tools");
    let plan = c
        .market_plan(j!({"harness": "claude", "action": "add", "source": dir}))
        .await;
    apply_and_leave(&c, &h.paths, &plan).await;
    let known = h.paths.claude_known_marketplaces();
    let added = || fs::read_to_string(&known).is_ok_and(|t| t.contains("slow-tools"));
    assert!(!added(), "the CLI ended before the client left");
    wait_until("the addition", added).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while c.backups().await[0]["status"] != "applied" {
        assert!(Instant::now() < deadline, "the backup is not applied");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let plan = c
        .market_plan(j!({"harness": "copilot", "action": "list"}))
        .await;
    apply_and_leave(&c, &h.paths, &plan).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(info) = listed(&c.market().await) {
            assert_eq!(info["ok"], true, "{info}");
            break;
        }
        assert!(Instant::now() < deadline, "the list was not held");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
