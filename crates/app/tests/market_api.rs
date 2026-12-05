//! `/api/market*` behind the guard, offline (the server may reach no host).
//! A marketplace's plan is made from files alone. The CLIs on the `PATH`
//! are the stand-ins of `crates/core/tests/cli_stub`, and nothing here
//! starts one.

#[path = "../../core/tests/cli_stub/mod.rs"]
mod cli_stub;
mod common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use acm_app::rawhttp::Request;
use acm_core::paths::Paths;
use common::{json, login, send, start_with_home};

const LONG: Duration = Duration::from_secs(600);

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Every file under `dir` except `.acm`, with its contents.
fn tree(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        if e.file_name() == ".acm" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            tree(&p, out);
        } else {
            out.push((p.display().to_string(), fs::read(&p).unwrap()));
        }
    }
}

#[tokio::test]
async fn market_api_is_guarded_and_works_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let mk = home.join(".claude/plugins/marketplaces/mk");
    write(
        &home.join(".claude/plugins/known_marketplaces.json"),
        &serde_json::json!({"mk": {"source": {"source": "github", "repo": "fake-owner/mk"},
            "installLocation": mk.to_string_lossy()}})
        .to_string(),
    );
    write(
        &mk.join(".claude-plugin/marketplace.json"),
        r#"{"name":"mk","plugins":[{"name":"alpha","description":"<b>bold</b>","homepage":"javascript:alert(1)"}]}"#,
    );
    let mut before = Vec::new();
    tree(&home, &mut before);

    let stub = tmp.path().join("stub-bin");
    let paths = Paths::from_home(&home).with_cli_path(cli_stub::install(&stub));
    let srv = start_with_home(LONG, paths.clone()).await;
    let port = srv.port;

    // No session: refused before anything is loaded.
    let res = send(port, Request::new("GET", "/api/market", port)).await;
    assert_eq!(res.status, 401);
    let cookie = login(port, &srv.initial_code).await;
    // Another site cannot trigger a refresh.
    let res = send(
        port,
        Request::new("POST", "/api/market/refresh", port)
            .header("Cookie", cookie.clone())
            .header("Origin", "https://evil.example"),
    )
    .await;
    assert_eq!(res.status, 403);

    let get = |path: &'static str| {
        let cookie = cookie.clone();
        async move {
            send(
                port,
                Request::new("GET", path, port).header("Cookie", cookie),
            )
            .await
        }
    };
    let res = get("/api/market").await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(res.header("cache-control"), Some("no-store"));
    let body = json(&res);
    let sources = body["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 5);
    let by = |id: &str| sources.iter().find(|s| s["id"] == id).unwrap().clone();
    // The disk source works; the network sources fail on their own.
    assert_eq!(by("claude-plugins")["state"], "ok");
    assert_eq!(by("claude-plugins")["origin"], "disk");
    for id in ["mcp-registry", "skill-repos", "copilot-plugins"] {
        let s = by(id);
        assert_eq!(s["state"], "error", "{id}: {s}");
        assert!(
            s["messages"][0]["ja"]
                .as_str()
                .unwrap()
                .contains("許可していない接続先"),
            "{s}"
        );
    }
    assert_eq!(by("codex-plugins")["state"], "none");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let alpha = &items[0];
    assert_eq!(alpha["name"], "alpha");
    assert_eq!(alpha["description"], "<b>bold</b>");
    assert!(alpha.get("links").is_none(), "{alpha}");
    assert!(alpha.get("detailUrl").is_none());

    // Details: by id only.
    let id = alpha["id"].as_str().unwrap().to_string();
    let path: &'static str = Box::leak(format!("/api/market/items/{id}").into_boxed_str());
    let res = get(path).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res)["description"], "<b>bold</b>");
    assert_eq!(get("/api/market/items/0123456789abcdef").await.status, 404);
    assert_eq!(get("/api/market/items/..%2f..%2fx").await.status, 404);

    // The refresh is POST only: a GET (a link, a prefetch) does not refresh.
    assert_eq!(get("/api/market/refresh").await.status, 405);

    // The refresh answers the same way.
    let res = send(
        port,
        Request::new("POST", "/api/market/refresh", port)
            .header("Cookie", cookie.clone())
            .header("Origin", format!("http://127.0.0.1:{port}")),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text());

    // What the plugin sources say about managing them: the rows, what can
    // be added, and no answer of Copilot's list (nobody asked).
    let body = json(&get("/api/market").await);
    let sources = body["sources"].as_array().unwrap();
    for s in sources {
        let plugins = s["id"].as_str().unwrap().ends_with("-plugins");
        assert_eq!(s.get("add").is_some(), plugins, "{s}");
        assert!(s.get("cliList").is_none(), "{s}");
        if plugins {
            assert_eq!(s["add"]["can"], true, "{s}");
        }
    }
    let mk = sources
        .iter()
        .find(|s| s["id"] == "claude-plugins")
        .unwrap()["markets"][0]
        .clone();
    assert_eq!(mk["name"], "mk", "{mk}");
    assert_eq!(mk["removable"], true, "{mk}");

    // A marketplace's plan: behind the guard, POST only, and made without
    // the network (which the server may not reach anyway).
    let url = "/api/market/plans";
    let res = send(port, Request::new("POST", url, port)).await;
    assert_eq!(res.status, 401);
    let res = send(
        port,
        Request::new("POST", url, port)
            .header("Cookie", cookie.clone())
            .header("Origin", "https://evil.example"),
    )
    .await;
    assert_eq!(res.status, 403);
    assert_eq!(get("/api/market/plans").await.status, 405);
    for body in [
        serde_json::json!({"harness": "claude", "action": "remove", "marketplaceId": mk["id"]}),
        serde_json::json!({"harness": "claude", "action": "add", "source": "fake-owner/other"}),
        serde_json::json!({"harness": "copilot", "action": "add", "source": "fake-owner/other"}),
        serde_json::json!({"harness": "codex", "action": "add", "source": "https://example.com/x.git"}),
        serde_json::json!({"harness": "copilot", "action": "list"}),
    ] {
        let mut req = Request::new("POST", url, port)
            .header("Cookie", cookie.clone())
            .header("Origin", format!("http://127.0.0.1:{port}"))
            .header("Content-Type", "application/json");
        req.body = Box::leak(serde_json::to_vec(&body).unwrap().into_boxed_slice());
        let res = send(port, req).await;
        assert_eq!(res.status, 200, "{body}: {}", res.text());
        assert_eq!(json(&res)["kind"], "market", "{}", res.text());
    }
    assert!(
        !stub.join("node_modules/stub/calls.log").exists(),
        "a CLI was started"
    );
    assert!(!paths.backups_dir().exists(), "a plan wrote a backup");

    // Nothing outside ~/.acm was written.
    let mut after = Vec::new();
    tree(&home, &mut after);
    assert_eq!(before, after);
    srv.shutdown();
}
