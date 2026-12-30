//! In-process tests of the request guard, the code exchange and the P1 API.

mod common;

use std::time::Duration;

use acm_app::app_update::{Request as Ask, Stage};
use acm_app::rawhttp::Request;
use acm_app::server::{LAUNCH_CODE_PATH, RELAUNCH_HEADER, SHOW_PATH};
use common::{RELAUNCH_SECRET, TIMEOUT, json, login, send, start};

const LONG: Duration = Duration::from_secs(600);

#[tokio::test]
async fn host_mismatch_is_rejected_before_anything_else() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let bad_hosts = [
        Some("evil.example:80".to_string()),
        Some(format!("evil.example:{port}")),
        Some(format!("127.0.0.1:{}", port.wrapping_add(1))),
        Some("127.0.0.1".to_string()),
        Some(format!("0.0.0.0:{port}")),
        Some(format!("[::1]:{port}")),
    ];
    for host in &bad_hosts {
        for path in ["/api/health", "/", "/index.html"] {
            let res = send(
                port,
                Request::new("GET", path, port)
                    .host(host.as_deref())
                    .header("Cookie", cookie.clone()),
            )
            .await;
            assert_eq!(res.status, 421, "host {host:?} path {path}");
            assert!(res.header("content-security-policy").is_some());
        }
    }
    // Missing Host is rejected too (hyper may answer 400 itself; either is a rejection).
    let res = send(port, Request::new("GET", "/api/health", port).host(None)).await;
    assert!(res.status == 421 || res.status == 400, "got {}", res.status);

    // localhost:<port> is accepted.
    let res = send(
        port,
        Request::new("GET", "/api/health", port)
            .host(Some(&format!("localhost:{port}")))
            .header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);
}

#[tokio::test]
async fn foreign_origin_and_cross_site_fetch_are_rejected() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;

    for origin in [
        "http://evil.example".to_string(),
        "null".to_string(),
        format!("http://localhost:{port}"), // Host is 127.0.0.1, so this is another origin
        format!("https://127.0.0.1:{port}"),
        format!("http://127.0.0.1:{}", port.wrapping_add(1)),
    ] {
        let res = send(
            port,
            Request::new("POST", "/api/shutdown", port)
                .header("Origin", origin.clone())
                .header("Cookie", cookie.clone()),
        )
        .await;
        assert_eq!(res.status, 403, "origin {origin}");
        assert_eq!(json(&res)["error"], "forbidden_origin");
    }
    for site in ["cross-site", "same-site"] {
        let res = send(
            port,
            Request::new("GET", "/api/health", port)
                .header("Sec-Fetch-Site", site)
                .header("Cookie", cookie.clone()),
        )
        .await;
        assert_eq!(res.status, 403, "sec-fetch-site {site}");
    }

    // Same origin and same-origin fetch metadata pass.
    let res = send(
        port,
        Request::new("GET", "/api/health", port)
            .header("Origin", format!("http://127.0.0.1:{port}"))
            .header("Sec-Fetch-Site", "same-origin")
            .header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);

    // The server is still running: the rejected shutdowns had no effect.
    assert!(!*srv.state.subscribe_shutdown().borrow());
}

#[tokio::test]
async fn api_requires_session_cookie() {
    let srv = start(LONG).await;
    let port = srv.port;
    for (method, path) in [
        ("GET", "/api/health"),
        ("GET", "/api/assets"),
        ("POST", "/api/shutdown"),
        ("GET", "/api/nope"),
    ] {
        let res = send(port, Request::new(method, path, port)).await;
        assert_eq!(res.status, 401, "{method} {path}");
        assert_eq!(json(&res)["error"], "unauthorized");
        assert_eq!(res.header("cache-control"), Some("no-store"));
    }
    let res = send(
        port,
        Request::new("GET", "/api/health", port).header("Cookie", "acm_session=deadbeef"),
    )
    .await;
    assert_eq!(res.status, 401);
    // The one-time code itself is not a session token.
    let res = send(
        port,
        Request::new("GET", "/api/health", port)
            .header("Cookie", format!("acm_session={}", srv.initial_code)),
    )
    .await;
    assert_eq!(res.status, 401);
}

#[tokio::test]
async fn used_code_with_a_valid_session_redirects_home() {
    let srv = start(LONG).await;
    let port = srv.port;
    let path = format!("/?code={}", srv.initial_code);
    let cookie = login(port, &srv.initial_code).await;
    // Reloading the launch URL (code already used) while signed in.
    let res = send(
        port,
        Request::new("GET", &path, port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 303);
    assert_eq!(res.header("location"), Some("/"));
    assert!(res.header("set-cookie").is_none());
    // An unknown code with a valid session behaves the same.
    let res = send(
        port,
        Request::new("GET", "/?code=0123abcd", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 303);
    // Without a session it is still refused.
    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 403);
    // A forged cookie does not count as a session.
    let res = send(
        port,
        Request::new("GET", &path, port).header("Cookie", "acm_session=deadbeef"),
    )
    .await;
    assert_eq!(res.status, 403);
}

#[tokio::test]
async fn head_does_not_consume_the_code() {
    let srv = start(LONG).await;
    let port = srv.port;
    let path = format!("/?code={}", srv.initial_code);
    let res = send(port, Request::new("HEAD", &path, port)).await;
    assert_ne!(res.status, 303);
    assert!(res.header("set-cookie").is_none());
    // The code is still good for the real GET.
    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 303);
    assert!(res.header("set-cookie").is_some());
}

#[tokio::test]
async fn huge_idle_timeout_does_not_panic() {
    let srv = start(Duration::MAX).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    for _ in 0..2 {
        let res = send(
            port,
            Request::new("GET", "/api/health", port).header("Cookie", cookie.clone()),
        )
        .await;
        assert_eq!(res.status, 200);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!*srv.state.subscribe_shutdown().borrow());
    srv.shutdown();
    tokio::time::timeout(TIMEOUT, srv.wait())
        .await
        .expect("stops")
        .unwrap();
}

#[tokio::test]
async fn code_exchange_sets_cookie_once() {
    let srv = start(LONG).await;
    let port = srv.port;
    let path = format!("/?code={}", srv.initial_code);

    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 303);
    assert_eq!(res.header("location"), Some("/"));
    let set_cookie = res.header("set-cookie").unwrap();
    assert!(set_cookie.starts_with("acm_session="));
    for attr in ["HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(set_cookie.contains(attr), "missing {attr} in {set_cookie}");
    }
    let cookie = set_cookie.split(';').next().unwrap().to_string();

    // Second use of the same code fails and sets no cookie.
    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 403);
    assert!(res.header("set-cookie").is_none());
    assert!(res.text().contains("acm.exe をもう一度起動してください"));

    // A random code fails too.
    let res = send(port, Request::new("GET", "/?code=0123abcd", port)).await;
    assert_eq!(res.status, 403);

    // The cookie from the first exchange works.
    let res = send(
        port,
        Request::new("GET", "/api/health", port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 200);
}

#[tokio::test]
async fn health_and_assets_with_cookie() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;

    let res = send(
        port,
        Request::new("GET", "/api/health", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);
    let body = json(&res);
    assert_eq!(body["ok"], true);
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert!(
        res.header("content-type")
            .unwrap()
            .starts_with("application/json")
    );
    assert_eq!(res.header("cache-control"), Some("no-store"));
    assert_eq!(res.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(res.header("referrer-policy"), Some("no-referrer"));
    let csp = res.header("content-security-policy").unwrap();
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("frame-ancestors 'none'"));

    let res = send(
        port,
        Request::new("GET", "/api/assets", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 200);
    let body = json(&res);
    assert!(body["assets"].as_array().unwrap().is_empty());
    let harnesses = body["harnesses"].as_array().unwrap();
    let ids: Vec<&str> = harnesses
        .iter()
        .map(|h| h["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["claude", "copilot", "opencode", "codex", "strata"]);
    assert!(harnesses.iter().all(|h| h["detected"] == false));

    let res = send(
        port,
        Request::new("GET", "/api/nope", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 404);

    let res = send(
        port,
        Request::new("GET", "/api/shutdown", port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 405);
}

#[tokio::test]
async fn index_requires_cookie_or_code() {
    let srv = start(LONG).await;
    let port = srv.port;

    for path in ["/", "/index.html", "/some/spa/route"] {
        let res = send(port, Request::new("GET", path, port)).await;
        assert_eq!(res.status, 401, "{path}");
        assert!(res.header("content-type").unwrap().starts_with("text/html"));
        assert!(res.text().contains("acm.exe をもう一度起動してください"));
    }

    let cookie = login(port, &srv.initial_code).await;
    for path in ["/", "/index.html", "/some/spa/route"] {
        let res = send(
            port,
            Request::new("GET", path, port).header("Cookie", cookie.clone()),
        )
        .await;
        assert_eq!(res.status, 200, "{path}");
        assert_eq!(res.header("content-type"), Some("text/html; charset=utf-8"));
        assert_eq!(res.header("cache-control"), Some("no-store"));
        assert!(res.text().to_ascii_lowercase().contains("<html"));
    }

    // Missing files with an extension are 404, not the SPA page.
    let res = send(
        port,
        Request::new("GET", "/assets/missing.js", port).header("Cookie", cookie.clone()),
    )
    .await;
    assert_eq!(res.status, 404);
    // Traversal attempts are 404.
    for path in ["/../Cargo.toml", "/assets/..%2f..%2fCargo.toml", "/a\\b"] {
        let res = send(port, Request::new("GET", path, port)).await;
        assert!(
            res.status == 404 || res.status == 400,
            "{path}: {}",
            res.status
        );
    }
    // Only GET/HEAD on non-API paths.
    let res = send(
        port,
        Request::new("POST", "/", port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 405);
}

#[tokio::test]
async fn launch_code_endpoint_needs_secret_and_no_origin() {
    let srv = start(LONG).await;
    let port = srv.port;

    let res = send(port, Request::new("POST", LAUNCH_CODE_PATH, port)).await;
    assert_eq!(res.status, 401);
    let res = send(
        port,
        Request::new("POST", LAUNCH_CODE_PATH, port).header(RELAUNCH_HEADER, "wrong"),
    )
    .await;
    assert_eq!(res.status, 401);
    let res = send(
        port,
        Request::new("POST", LAUNCH_CODE_PATH, port)
            .header(RELAUNCH_HEADER, RELAUNCH_SECRET)
            .header("Origin", format!("http://127.0.0.1:{port}")),
    )
    .await;
    assert_eq!(res.status, 403);
    let res = send(
        port,
        Request::new("POST", LAUNCH_CODE_PATH, port)
            .host(Some("evil.example"))
            .header(RELAUNCH_HEADER, RELAUNCH_SECRET),
    )
    .await;
    assert_eq!(res.status, 421);

    let res = send(
        port,
        Request::new("POST", LAUNCH_CODE_PATH, port).header(RELAUNCH_HEADER, RELAUNCH_SECRET),
    )
    .await;
    assert_eq!(res.status, 200);
    let code = json(&res)["code"].as_str().unwrap().to_string();
    assert_ne!(code, srv.initial_code);
    let cookie = login(port, &code).await;
    let res = send(
        port,
        Request::new("GET", "/api/health", port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 200);
}

#[tokio::test]
async fn shutdown_stops_the_server() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let res = send(
        port,
        Request::new("POST", "/api/shutdown", port)
            .header("Origin", format!("http://127.0.0.1:{port}"))
            .header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 200);
    assert_eq!(json(&res)["ok"], true);
    tokio::time::timeout(TIMEOUT, srv.wait())
        .await
        .expect("server stops")
        .expect("clean exit");
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err(),
        "port must be closed"
    );
}

#[tokio::test]
async fn idle_timeout_stops_the_server() {
    let srv = start(Duration::from_millis(300)).await;
    tokio::time::timeout(TIMEOUT, srv.wait())
        .await
        .expect("idle shutdown")
        .expect("clean exit");
}

#[tokio::test]
async fn authenticated_requests_postpone_idle_shutdown() {
    // Margins wide enough for a loaded machine: a request every 300 ms
    // against an idle limit of 2 s (it failed once with 200 ms against
    // 600 ms), for longer than the limit.
    let idle = Duration::from_millis(2000);
    let srv = start(idle).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let stopped = srv.state.subscribe_shutdown();
    let started = std::time::Instant::now();
    while started.elapsed() < idle * 3 / 2 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let res = send(
            port,
            Request::new("GET", "/api/health", port).header("Cookie", cookie.clone()),
        )
        .await;
        assert_eq!(res.status, 200);
    }
    assert!(!*stopped.borrow(), "activity keeps the server alive");
    // Unauthenticated requests do not count as activity: the server stops
    // while they go on.
    let started = std::time::Instant::now();
    while !*stopped.borrow() && started.elapsed() < idle * 4 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let req = Request::new("GET", "/api/health", port);
        let _ = acm_app::rawhttp::send(port, &req, TIMEOUT).await;
    }
    assert!(
        *stopped.borrow(),
        "unauthenticated requests kept the server alive"
    );
    tokio::time::timeout(TIMEOUT, srv.wait())
        .await
        .expect("idle shutdown")
        .expect("clean exit");
}

#[tokio::test]
async fn the_window_is_shown_for_another_acm_only() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    // The session of the screen is not enough; the relaunch secret is needed.
    let res = send(
        port,
        Request::new("POST", SHOW_PATH, port).header("Cookie", cookie),
    )
    .await;
    assert_eq!(res.status, 401);
    let ask = || Request::new("POST", SHOW_PATH, port).header(RELAUNCH_HEADER, RELAUNCH_SECRET);
    let res = send(port, ask()).await;
    assert_eq!(json(&res)["shown"], false, "no window yet");
    let (tx, rx) = std::sync::mpsc::channel();
    srv.state.on_show(move || tx.send(()).unwrap());
    let res = send(port, ask()).await;
    assert_eq!((res.status, &json(&res)["shown"]), (200, &true.into()));
    assert!(rx.try_recv().is_ok());
}

#[tokio::test]
async fn the_update_of_acm_is_told_and_asked_for() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let req = |method, path| Request::new(method, path, port).header("Cookie", cookie.clone());

    // Without a window nobody looks for updates.
    let res = send(port, req("GET", "/api/app-update")).await;
    let body = json(&res);
    assert_eq!(body["supported"], false);
    assert_eq!(body["state"], "idle");
    assert_eq!(body["current"], env!("CARGO_PKG_VERSION"));

    let (tx, rx) = std::sync::mpsc::channel();
    srv.state.app_update().listen(move |r| tx.send(r).unwrap());
    let res = send(port, req("POST", "/api/app-update/check")).await;
    assert_eq!(json(&res)["supported"], true);
    assert_eq!(rx.try_recv(), Ok(Ask::Check));

    srv.state.app_update().set(Stage::Ready {
        version: "9.9.9".into(),
    });
    let body = json(&send(port, req("GET", "/api/app-update")).await);
    assert_eq!(
        (&body["state"], &body["version"]),
        (&"ready".into(), &"9.9.9".into())
    );
    send(port, req("POST", "/api/app-update/install")).await;
    assert_eq!(rx.try_recv(), Ok(Ask::Install));

    // No session, no update.
    let res = send(port, Request::new("POST", "/api/app-update/install", port)).await;
    assert_eq!(res.status, 401);
}
