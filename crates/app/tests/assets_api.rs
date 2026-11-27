//! `/api/assets` and `/api/assets/{id}/content` against the fake HOME fixture.

mod common;
#[path = "../../core/tests/fixture/mod.rs"]
mod fixture;

use std::time::Duration;

use acm_app::rawhttp::Request;
use common::{json, login, send, start_with_home};

const LONG: Duration = Duration::from_secs(600);

/// `v` with every sentence (`{"ja": …, "en": …}`) replaced by its Japanese
/// (the core snapshot is the Japanese projection).
fn japanese(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(m)
            if m.len() == 2
                && m.get("ja").is_some_and(Value::is_string)
                && m.get("en").is_some_and(Value::is_string) =>
        {
            m["ja"].clone()
        }
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, japanese(v))).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(japanese).collect()),
        other => other,
    }
}

fn id_of(body: &serde_json::Value, kind: &str, name: &str) -> String {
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

#[tokio::test]
async fn assets_and_content_over_http() {
    let fx = fixture::build();
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let get = |path: String| {
        let cookie = cookie.clone();
        async move {
            send(
                port,
                Request::new("GET", &path, port).header("Cookie", cookie),
            )
            .await
        }
    };

    let res = get("/api/assets".into()).await;
    assert_eq!(res.status, 200);
    assert_eq!(res.header("cache-control"), Some("no-store"));
    let text = res.text();
    for s in fixture::SECRETS {
        assert!(!text.contains(s), "{s} leaked over HTTP");
    }
    let body = json(&res);
    // `enabled` is always present, `null` when unknown.
    let dplug = body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "dplug")
        .unwrap();
    assert!(dplug.as_object().unwrap().contains_key("enabled"));
    assert!(dplug["enabled"].is_null());

    // Same JSON as the core snapshot (the HTTP layer adds nothing), once
    // the sentences are projected to Japanese like the snapshot.
    let snapshot: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../core/tests/snapshots/fixture_assets.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(japanese(body.clone()), snapshot);

    // Content of a linked skill.
    let id = id_of(&body, "skill", "linked-skill");
    let res = get(format!("/api/assets/{id}/content")).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let c = json(&res);
    assert_eq!(c["file"], "SKILL.md");
    assert_eq!(c["path"], "~/.agents/skills/linked-skill/SKILL.md");
    assert_eq!(c["truncated"], false);
    assert!(
        c["text"]
            .as_str()
            .unwrap()
            .contains("Body of linked-skill.")
    );
    let keys: Vec<&String> = c.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["file", "path", "text", "truncated"]);

    // MCP servers and plugins have no content.
    for (kind, name) in [("mcp", "user-srv"), ("plugin", "demo")] {
        let id = id_of(&body, kind, name);
        let res = get(format!("/api/assets/{id}/content")).await;
        assert_eq!(res.status, 404, "{kind} {name}");
    }
    // Unknown and malformed ids.
    for path in [
        "/api/assets/0000000000000000/content",
        "/api/assets/..%2f..%2fx/content",
        "/api/assets/ABCDEF0123456789/content",
        "/api/assets/abc/content",
    ] {
        let res = get(path.into()).await;
        assert_eq!(res.status, 404, "{path}");
        assert_eq!(json(&res)["error"], "not_found");
    }
}

#[tokio::test]
async fn content_is_truncated_at_256_kib() {
    let fx = fixture::build();
    let big = "あ".repeat(100_000); // 300 000 bytes of 3-byte characters
    fixture::write(
        &fx.home.join(".claude/agents/big.md"),
        &format!("---\ndescription: big\n---\n{big}"),
    );
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let res = send(
        port,
        Request::new("GET", "/api/assets", port).header("Cookie", cookie.clone()),
    )
    .await;
    let id = id_of(&json(&res), "agent", "big");
    let res = send(
        port,
        Request::new("GET", &format!("/api/assets/{id}/content"), port)
            .header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);
    let c = json(&res);
    assert_eq!(c["truncated"], true);
    let text = c["text"].as_str().unwrap();
    assert!(text.len() <= 256 * 1024);
    assert!(!text.contains('\u{fffd}'), "no broken character at the cut");
}

#[tokio::test]
async fn content_requires_session_and_same_origin() {
    let fx = fixture::build();
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let port = srv.port;
    let res = send(
        port,
        Request::new("GET", "/api/assets/0123456789abcdef/content", port),
    )
    .await;
    assert_eq!(res.status, 401);
    let cookie = login(port, &srv.initial_code).await;
    let res = send(
        port,
        Request::new("GET", "/api/assets/0123456789abcdef/content", port)
            .header("Cookie", cookie)
            .header("Sec-Fetch-Site", "cross-site"),
    )
    .await;
    assert_eq!(res.status, 403);
}

/// A hard link to a credential file (as an agent) never reaches the browser:
/// the list has no contents and the content endpoint refuses it.
#[tokio::test]
async fn credential_hard_link_is_refused_over_http() {
    let fx = fixture::build();
    std::fs::hard_link(
        fx.home.join(".claude/.credentials.json"),
        fx.home.join(".claude/agents/innocent.md"),
    )
    .unwrap();
    let srv = start_with_home(LONG, fx.paths.clone()).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let res = send(
        port,
        Request::new("GET", "/api/assets", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert!(!res.text().contains("CRED-SECRET"));
    let id = id_of(&json(&res), "agent", "innocent");
    let res = send(
        port,
        Request::new("GET", &format!("/api/assets/{id}/content"), port)
            .header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 403);
    assert_eq!(json(&res)["error"], "forbidden");
    assert!(!res.text().contains("CRED-SECRET"));
}
