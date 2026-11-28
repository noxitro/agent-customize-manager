//! The write API (P4a) against the fake HOME fixture: plans, approval by
//! digest, application, backups and restores, and the request guard in
//! front of them.

#[path = "../../core/tests/cli_stub/mod.rs"]
mod cli_stub;
mod common;
#[path = "../../core/tests/fixture/mod.rs"]
mod fixture;

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use acm_app::rawhttp::{Request, Response};
use acm_app::server;
use acm_core::market::net::Policy;
use acm_core::write::engine::Hooks;
use common::{RELAUNCH_SECRET, json, login, send, start_with_home};
use serde_json::{Value, json as j};
use tokio::net::TcpListener;

const LONG: Duration = Duration::from_secs(600);

struct Client {
    port: u16,
    cookie: String,
}

impl Client {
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

    /// POST without a body (the restore plan takes none).
    async fn post_empty(&self, path: &str) -> Response {
        send(
            self.port,
            Request::new("POST", path, self.port)
                .header("Cookie", self.cookie.clone())
                .header("Origin", format!("http://127.0.0.1:{}", self.port)),
        )
        .await
    }

    async fn id_of(&self, kind: &str, name: &str) -> String {
        let body = json(&self.get("/api/assets").await);
        body["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == kind && a["name"] == name)
            .unwrap_or_else(|| panic!("{kind} {name}"))["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn plan(&self, kind: &str, name: &str, enabled: bool) -> Value {
        let id = self.id_of(kind, name).await;
        let res = self
            .post("/api/plans", &j!({"assetId": id, "enabled": enabled}))
            .await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)
    }

    async fn apply(&self, plan: &Value) -> Response {
        let path = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
        self.post(&path, &j!({"digest": plan["digest"]})).await
    }
}

async fn client(paths: acm_core::paths::Paths) -> (server::RunningServer, Client) {
    let srv = start_with_home(LONG, paths).await;
    let cookie = login(srv.port, &srv.initial_code).await;
    let port = srv.port;
    (srv, Client { port, cookie })
}

fn read(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap()
}

/// The error body says `what` in both languages, sentence by sentence.
fn says(res: &Response, what: &str) {
    let v = json(res);
    for l in ["ja", "en"] {
        let m = v["message"][l].as_str().unwrap_or_default();
        assert!(m.contains(what), "message.{l} lacks {what}: {v}");
    }
    let lines = v["lines"].as_array().expect("lines");
    assert!(!lines.is_empty(), "{v}");
    assert!(
        lines
            .iter()
            .all(|t| t["ja"].is_string() && t["en"].is_string()),
        "{v}"
    );
}

/// The error body names the backup folder apart (the screen opens it).
fn names_the_backup(res: &Response) {
    let v = json(res);
    let dir = v["backupDir"].as_str().unwrap_or_default();
    assert!(dir.starts_with("~/.acm/backups/"), "{v}");
    for l in ["ja", "en"] {
        assert!(
            v["backup"][l].as_str().unwrap_or_default().contains(dir),
            "backup.{l}: {v}"
        );
    }
}

#[tokio::test]
async fn plan_apply_backup_restore_over_http() {
    let fx = fixture::build();
    let (_srv, c) = client(fx.paths.clone()).await;
    let settings = fx.paths.copilot_settings();
    let original = read(&settings);

    // A plan that cuts an MCP server (env, args, URL) out of ~/.claude.json.
    let mcp = c.plan("mcp", "user-srv", false).await.to_string();
    for s in fixture::SECRETS {
        assert!(!mcp.contains(s), "{s} leaked in the MCP plan");
    }
    assert!(mcp.contains("mcpServers.user-srv"), "{mcp}");
    let plan = c.plan("skill", "cop-only", false).await;
    let text = plan.to_string();
    for s in fixture::SECRETS {
        assert!(!text.contains(s), "{s} leaked in the plan");
    }
    assert_eq!(plan["kind"], "toggle");
    assert_eq!(plan["effects"][0]["harness"], "copilot");
    assert_eq!(plan["effects"][0]["after"], false);
    assert_eq!(plan["files"][0]["path"], "~/.copilot/settings.json");
    assert_eq!(plan["files"][0]["lines"][0]["key"], "disabledSkills[]");
    assert_eq!(plan["files"][0]["lines"][0]["after"], "\"cop-only\"");
    assert!(
        plan["backupDir"]
            .as_str()
            .unwrap()
            .starts_with("~/.acm/backups/")
    );

    // The approval must carry the plan's own digest.
    let wrong = c
        .post(
            &format!("/api/plans/{}/apply", plan["id"].as_str().unwrap()),
            &j!({"digest": "0".repeat(64)}),
        )
        .await;
    assert_eq!(wrong.status, 409, "{}", wrong.text());
    assert_eq!(json(&wrong)["error"], "digest_mismatch");
    assert_eq!(read(&settings), original, "nothing written");
    // A wrong approval uses the plan up: it has to be made again.
    let used = c.apply(&plan).await;
    assert_eq!(used.status, 404, "{}", used.text());
    assert_eq!(read(&settings), original, "nothing written");
    let plan = c.plan("skill", "cop-only", false).await;

    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let done = json(&res);
    assert_ne!(read(&settings), original);
    // A plan is used once.
    let again = c.apply(&plan).await;
    assert_eq!(again.status, 404);
    assert_eq!(json(&again)["error"], "plan_not_found");

    // The listing shows the new state of that harness.
    let body = json(&c.get("/api/assets").await);
    let a = body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "cop-only")
        .unwrap()
        .clone();
    assert_eq!(a["readers"][0]["enabled"], false);
    assert_eq!(a["readers"][0]["switchable"], true);

    // Backups, newest first; restoring goes through a plan too.
    let list = json(&c.get("/api/backups").await);
    let b = &list["backups"][0];
    assert_eq!(b["id"], done["backupId"]);
    assert_eq!(b["status"], "applied");
    assert_eq!(b["files"][0], "~/.copilot/settings.json");
    let res = c
        .post_empty(&format!(
            "/api/backups/{}/restore-plan",
            b["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let restore = json(&res);
    assert_eq!(restore["kind"], "restore");
    let res = c.apply(&restore).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(read(&settings), original, "back byte for byte");
    // Unknown and malformed backup ids.
    for id in ["20260101-000000-000000", "..", "x"] {
        let res = c
            .post_empty(&format!("/api/backups/{id}/restore-plan"))
            .await;
        assert_eq!(res.status, 404, "{id}");
    }
}

#[tokio::test]
async fn writes_sit_behind_the_guard() {
    let fx = fixture::build();
    let (_srv, c) = client(fx.paths.clone()).await;
    let original = read(&fx.paths.copilot_settings());
    let plan = c.plan("skill", "cop-only", false).await;
    let apply = format!("/api/plans/{}/apply", plan["id"].as_str().unwrap());
    // The guard answers before the body is read, so these carry none (a
    // body left unread makes Windows reset the connection).
    for path in [
        "/api/plans",
        apply.as_str(),
        "/api/backups/20260101-000000-000000/restore-plan",
    ] {
        // No session.
        let req = Request::new("POST", path, c.port)
            .header("Origin", format!("http://127.0.0.1:{}", c.port));
        assert_eq!(send(c.port, req).await.status, 401, "{path}");
        // Another site, with the session cookie (a CSRF attempt).
        let req = Request::new("POST", path, c.port)
            .header("Cookie", c.cookie.clone())
            .header("Origin", "http://evil.example");
        assert_eq!(send(c.port, req).await.status, 403, "{path}");
        let req = Request::new("POST", path, c.port)
            .header("Cookie", c.cookie.clone())
            .header("Sec-Fetch-Site", "cross-site");
        assert_eq!(send(c.port, req).await.status, 403, "{path}");
    }
    let res = send(c.port, Request::new("GET", "/api/backups", c.port)).await;
    assert_eq!(res.status, 401);
    // Still not applied: the right request works.
    assert_eq!(read(&fx.paths.copilot_settings()), original);
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    // Bad bodies.
    let res = c.post("/api/plans", &j!({"assetId": 1})).await;
    assert_eq!(res.status, 422);
    let res = c
        .post("/api/plans", &j!({"assetId": "../x", "enabled": true}))
        .await;
    assert_eq!(res.status, 404);
}

#[tokio::test]
async fn stale_and_refused_plans_report_why() {
    let fx = fixture::build();
    let (_srv, c) = client(fx.paths.clone()).await;
    let plan = c.plan("mcp", "local-http", false).await;
    let file = fx.paths.claude_json();
    let changed = String::from_utf8(read(&file))
        .unwrap()
        .replace("\"numStartups\": 3", "\"numStartups\": 9");
    std::fs::write(&file, &changed).unwrap();
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 409, "{}", res.text());
    assert_eq!(json(&res)["error"], "stale");
    says(&res, "~/.claude.json");
    assert_eq!(read(&file), changed.as_bytes());

    let id = c.id_of("skill", "dsh-skill").await;
    let res = c
        .post("/api/plans", &j!({"assetId": id, "enabled": false}))
        .await;
    assert_eq!(res.status, 422);
    assert_eq!(json(&res)["error"], "not_switchable");
    assert!(
        json(&res)["message"]["ja"]
            .as_str()
            .unwrap()
            .contains("Strata")
    );
    says(&res, "Strata");

    std::fs::write(fx.paths.copilot_settings(), "{oops").unwrap();
    let id = c.id_of("skill", "cop-only").await;
    let res = c
        .post(
            "/api/plans",
            &j!({"assetId": id, "enabled": false, "harnesses": ["copilot"]}),
        )
        .await;
    assert_eq!(res.status, 422);
    assert_eq!(json(&res)["error"], "parse");
}

#[tokio::test]
async fn a_failed_check_is_rolled_back_over_http() {
    let fx = fixture::build();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let hooks = Hooks {
        after_write: Some(Box::new(|p: &Path| {
            if p.ends_with("settings.json") {
                std::fs::write(p, b"{}").unwrap();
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
    let cookie = login(srv.port, &srv.initial_code).await;
    let c = Client {
        port: srv.port,
        cookie,
    };
    let plan = c.plan("skill", "cop-only", false).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 500, "{}", res.text());
    // The file now holds another program's content: it is left alone and
    // the answer points at the backup.
    assert_eq!(json(&res)["error"], "rollback_failed");
    assert!(
        json(&res)["message"]["ja"]
            .as_str()
            .unwrap()
            .contains("~/.acm/backups/"),
        "{}",
        res.text()
    );
    says(&res, "~/.acm/backups/");
    names_the_backup(&res);
    let left = json(&res)["left"].clone();
    assert_eq!(left, j!(["~/.copilot/settings.json"]), "{}", res.text());
    assert_eq!(read(&fx.paths.copilot_settings()), b"{}");
}

/// The idle timer fires while a write is in progress: the write finishes
/// and answers before the server stops.
#[tokio::test]
async fn idle_shutdown_waits_for_the_write() {
    let fx = fixture::build();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let hooks = Hooks {
        after_write: Some(Box::new(|_: &Path| {
            std::thread::sleep(Duration::from_millis(2500))
        })),
        ..Hooks::default()
    };
    let srv = server::start_with_hooks(
        listener,
        RELAUNCH_SECRET.into(),
        Duration::from_secs(2),
        fx.paths.clone(),
        Policy::deny_all(),
        hooks,
    )
    .await
    .unwrap();
    let cookie = login(srv.port, &srv.initial_code).await;
    let c = Client {
        port: srv.port,
        cookie,
    };
    let plan = c.plan("skill", "cop-only", false).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    // Then it stops by itself.
    tokio::time::timeout(Duration::from_secs(10), srv.wait())
        .await
        .expect("stops after the write")
        .unwrap();
}

/// A client that hangs up while its plan is being applied (the browser
/// closing mid-write) does not let go of the write lock early: the
/// shutdown, which waits on the same lock as every write, waits for the
/// end of the write, and the write runs to its end.
#[tokio::test]
async fn a_write_from_a_client_that_hangs_up_keeps_the_lock_to_its_end() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, mpsc};
    use tokio::io::AsyncWriteExt;

    let fx = fixture::build();
    let settings = fx.paths.copilot_settings();
    let original = read(&settings);
    // The first path waits (off the async thread) until the client is gone
    // and the shutdown has been asked for.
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
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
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
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let c = Client {
        port,
        cookie: cookie.clone(),
    };
    let plan = c.plan("skill", "cop-only", false).await;

    let body = serde_json::to_vec(&j!({"digest": plan["digest"]})).unwrap();
    let head = format!(
        "POST /api/plans/{id}/apply HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n\r\n",
        id = plan["id"].as_str().unwrap(),
        len = body.len(),
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(&body);
    let mut s = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    s.write_all(&out).await.unwrap();
    tokio::task::spawn_blocking(move || started_rx.recv_timeout(Duration::from_secs(10)))
        .await
        .unwrap()
        .expect("the write starts");
    // Half-closes and goes away without reading the answer; the server
    // drops the request on the end of the input.
    s.shutdown().await.unwrap();
    drop(s);
    tokio::time::sleep(Duration::from_millis(100)).await;

    let mut stop = tokio::spawn(async move {
        let c = Client { port, cookie };
        c.post_empty("/api/shutdown").await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(300), &mut stop)
            .await
            .is_err(),
        "the shutdown waits for the write of the client that hung up"
    );
    assert!(!*srv.state.subscribe_shutdown().borrow());
    release_tx.send(()).unwrap();
    let res = tokio::time::timeout(Duration::from_secs(10), stop)
        .await
        .expect("the shutdown goes on after the write")
        .unwrap();
    assert_eq!(res.status, 200, "{}", res.text());
    tokio::time::timeout(Duration::from_secs(10), srv.wait())
        .await
        .expect("stops after the write")
        .unwrap();
    // The write ran to its end: the file changed and its backup is there.
    assert_ne!(read(&settings), original, "the write ran to its end");
    let backups: Vec<_> = std::fs::read_dir(fx.paths.backups_dir()).unwrap().collect();
    assert_eq!(backups.len(), 1, "one backup");
}

/// A plan waits for its approval for a limited time.
#[tokio::test]
async fn plans_expire() {
    let fx = fixture::build();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let srv = server::start_with_options(
        listener,
        RELAUNCH_SECRET.into(),
        LONG,
        fx.paths.clone(),
        Policy::deny_all(),
        server::Options {
            plan_ttl: Duration::from_millis(800),
            ..server::Options::default()
        },
    )
    .await
    .unwrap();
    let cookie = login(srv.port, &srv.initial_code).await;
    let c = Client {
        port: srv.port,
        cookie,
    };
    let original = read(&fx.paths.copilot_settings());
    let plan = c.plan("skill", "cop-only", false).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 404, "{}", res.text());
    assert_eq!(json(&res)["error"], "plan_not_found");
    assert_eq!(read(&fx.paths.copilot_settings()), original);

    // A fresh plan still works.
    let plan = c.plan("skill", "cop-only", false).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
}

/// Only MAX_PLANS plans are kept; the oldest goes first (with the usual
/// 15-minute wait, so nothing expires during the test).
#[tokio::test]
async fn plans_are_capped() {
    let fx = fixture::build();
    let (_srv, c) = client(fx.paths.clone()).await;
    let original = read(&fx.paths.copilot_settings());
    let first = c.plan("skill", "cop-only", false).await;
    let second = c.plan("skill", "cop-only", false).await;
    let mut last = second.clone();
    for _ in 1..server::MAX_PLANS {
        last = c.plan("skill", "cop-only", false).await;
    }
    // MAX_PLANS + 1 made: the first is gone.
    let res = c.apply(&first).await;
    assert_eq!(res.status, 404, "{}", res.text());
    assert_eq!(json(&res)["error"], "plan_not_found");
    assert_eq!(read(&fx.paths.copilot_settings()), original);
    // The second is still kept (only one was dropped)...
    let res = c.apply(&second).await;
    assert_eq!(res.status, 200, "{}", res.text());
    // ...and the newest is kept too (its file changed since, so it is stale,
    // not missing).
    let res = c.apply(&last).await;
    assert_eq!(res.status, 409, "{}", res.text());
    assert_eq!(json(&res)["error"], "stale");
}

/// A plugin switch over HTTP: the plan shows the command it runs; a run
/// that does not reach the state answers with the reason and the backup.
#[tokio::test]
async fn plugin_switches_run_the_cli() {
    let fx = fixture::build();
    let stub = fx.home.join("stub-bin");
    let paths = fx.paths.clone().with_cli_path(cli_stub::install(&stub));
    let (_srv, c) = client(paths.clone()).await;
    let plan = c.plan("plugin", "demo", false).await;
    assert_eq!(plan["commands"][0]["program"], "claude");
    assert_eq!(
        plan["commands"][0]["args"],
        j!([
            "plugin",
            "disable",
            "demo@market",
            "--scope",
            "user",
            "--json"
        ])
    );
    assert_eq!(plan["files"][0]["predicted"], true);
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let s: Value = serde_json::from_slice(&read(&paths.claude_settings())).unwrap();
    assert_eq!(s["enabledPlugins"]["demo@market"], false);

    // A CLI that leaves the state as it was.
    let settings = paths.copilot_settings();
    std::fs::write(&settings, br#"{"enabledPlugins":{"cplug@cmarket":false}}"#).unwrap();
    let install = fx.home.join(".copilot/installed-plugins/cmarket/noop-plug");
    std::fs::create_dir_all(&install).unwrap();
    std::fs::write(install.join("plugin.json"), br#"{"name":"noop-plug"}"#).unwrap();
    let plan = c.plan("plugin", "noop-plug", false).await;
    let res = c.apply(&plan).await;
    assert_eq!(res.status, 502, "{}", res.text());
    assert_eq!(json(&res)["error"], "cli_failed");
    assert!(
        json(&res)["message"]["ja"]
            .as_str()
            .unwrap()
            .contains("~/.acm/backups/")
    );
    says(&res, "~/.acm/backups/");
    names_the_backup(&res);
    assert!(json(&res)["state"]["en"].is_string(), "{}", res.text());
}
