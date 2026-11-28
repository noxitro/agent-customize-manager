//! `GET` and `PATCH /api/prefs`, the saved preferences in the index page,
//! and the language of the answers outside the API.
//!
//! Every test that saves something has a home of its own (a temporary
//! folder): the shared absent home of `common::start` must stay absent.

mod common;

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use acm_app::rawhttp::{Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::market::net::Policy;
use acm_core::paths::Paths;
use common::{RELAUNCH_SECRET, absent_home, json, login, send, start, start_with_home};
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

    /// `PATCH /api/prefs` as the screen sends it.
    async fn patch(&self, body: &Value) -> Response {
        let bytes = serde_json::to_vec(body).unwrap();
        self.patch_raw(&bytes, Some("application/json")).await
    }

    async fn patch_raw(&self, body: &[u8], content_type: Option<&str>) -> Response {
        let mut req = Request::new("PATCH", "/api/prefs", self.port)
            .header("Cookie", self.cookie.clone())
            .header("Origin", format!("http://127.0.0.1:{}", self.port));
        if let Some(t) = content_type {
            req = req.header("Content-Type", t);
        }
        req.body = body;
        send(self.port, req).await
    }

    async fn prefs(&self) -> Value {
        let res = self.get("/api/prefs").await;
        assert_eq!(res.status, 200, "{}", res.text());
        json(&res)
    }
}

async fn client(paths: Paths) -> (RunningServer, Client) {
    let srv = start_with_home(LONG, paths).await;
    let cookie = login(srv.port, &srv.initial_code).await;
    let port = srv.port;
    (srv, Client { port, cookie })
}

/// A home of the test's own (`.0` removes it when dropped).
fn temp_home() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    (tmp, paths)
}

fn write_prefs(paths: &Paths, text: &str) {
    std::fs::create_dir_all(paths.state_dir()).unwrap();
    std::fs::write(paths.prefs_json(), text).unwrap();
}

fn file(paths: &Paths) -> Value {
    serde_json::from_slice(&std::fs::read(paths.prefs_json()).unwrap()).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Reading the preferences (the API and the index page) touches no disk.
#[tokio::test]
async fn reading_creates_nothing() {
    let srv = start(LONG).await;
    let port = srv.port;
    let cookie = login(port, &srv.initial_code).await;
    let c = Client { port, cookie };
    assert_eq!(c.prefs().await, j!({}));
    let res = c.get("/").await;
    assert_eq!(res.status, 200);
    assert!(
        res.text()
            .contains("<meta name=\"acm-prefs\" content=\"{}\">")
    );
    assert!(!absent_home().exists(), "the absent home stays absent");
}

#[tokio::test]
async fn a_change_is_saved_and_answered_in_full() {
    let (_tmp, paths) = temp_home();
    // A key a newer acm may have written, and an unknown kind's order.
    write_prefs(
        &paths,
        r#"{"version":1,"future":{"x":[1]},"lang":"ja","marketSort":{"agent":"name","plugin":"name"}}"#,
    );
    let (_srv, c) = client(paths.clone()).await;
    assert_eq!(
        c.prefs().await,
        j!({"lang": "ja", "marketSort": {"plugin": "name"}}),
        "only the typed preferences go to the screen"
    );

    let res = c.patch(&j!({"lang": "en", "kind": "mcp"})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(res.header("cache-control"), Some("no-store"));
    let all = j!({"lang": "en", "kind": "mcp", "marketSort": {"plugin": "name"}});
    assert_eq!(json(&res), all);
    assert_eq!(c.prefs().await, all);
    let saved = file(&paths);
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["lang"], "en");
    assert_eq!(saved["kind"], "mcp");
    assert_eq!(saved["future"], j!({"x": [1]}), "unknown keys are kept");

    // `null` removes a key; Browse's orders merge kind by kind.
    let res = c
        .patch(&j!({"kind": null, "marketSort": {"skill": "name", "plugin": null}}))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    let all = j!({"lang": "en", "marketSort": {"skill": "name"}});
    assert_eq!(json(&res), all);
    let saved = file(&paths);
    assert!(saved.get("kind").is_none(), "{saved}");
    assert_eq!(saved["marketSort"], j!({"skill": "name"}));
    assert_eq!(saved["future"], j!({"x": [1]}));
    // No temporary file is left.
    assert_eq!(names(&paths.state_dir()), ["prefs.json"]);

    // The next start reads what was saved.
    let (_srv, c) = client(paths.clone()).await;
    assert_eq!(c.prefs().await, all);
}

/// Two tabs that change different keys do not undo each other.
#[tokio::test]
async fn changes_to_different_keys_keep_each_other() {
    let (_tmp, paths) = temp_home();
    let (_srv, c) = client(paths.clone()).await;
    let a = j!({"lang": "en"});
    let b = j!({"sort": "name"});
    let d = j!({"marketKind": "skill"});
    let (ra, rb, rd) = tokio::join!(c.patch(&a), c.patch(&b), c.patch(&d));
    for r in [&ra, &rb, &rd] {
        assert_eq!(r.status, 200, "{}", r.text());
    }
    let all = j!({"lang": "en", "sort": "name", "marketKind": "skill"});
    assert_eq!(c.prefs().await, all);
    let saved = file(&paths);
    for k in ["lang", "sort", "marketKind"] {
        assert_eq!(saved[k], all[k], "{k}");
    }
    assert_eq!(names(&paths.state_dir()), ["prefs.json"]);
}

/// A change that changes nothing writes nothing (and creates no folder).
#[tokio::test]
async fn a_change_that_changes_nothing_writes_nothing() {
    let (_tmp, paths) = temp_home();
    let (_srv, c) = client(paths.clone()).await;
    for body in [j!({}), j!({"lang": null}), j!({"marketSort": null})] {
        let res = c.patch(&body).await;
        assert_eq!(res.status, 200, "{body}: {}", res.text());
        assert_eq!(json(&res), j!({}));
    }
    assert!(!paths.state_dir().exists());
}

#[tokio::test]
async fn changes_that_do_not_fit_are_refused() {
    let (_tmp, paths) = temp_home();
    write_prefs(&paths, r#"{"version":1,"lang":"ja"}"#);
    let before = std::fs::read(paths.prefs_json()).unwrap();
    let (_srv, c) = client(paths.clone()).await;
    for body in [
        j!({"theme": "dark"}),
        j!({"lang": "en", "view": "browse"}),
        j!({"lang": "fr"}),
        j!({"kind": "skills"}),
        j!({"sort": 1}),
        j!({"marketSort": {"skill": "installs"}}),
        j!({"marketSort": "name"}),
        j!(["lang", "en"]),
        j!("en"),
    ] {
        let res = c.patch(&body).await;
        assert_eq!(res.status, 422, "{body}: {}", res.text());
        assert_eq!(json(&res)["error"], "bad_request", "{body}");
    }
    // Not JSON at all, or not said to be JSON.
    let res = c.patch_raw(b"{lang", Some("application/json")).await;
    assert_eq!(res.status, 422, "{}", res.text());
    for t in [
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        None,
    ] {
        let res = c.patch_raw(br#"{"lang":"en"}"#, t).await;
        assert_eq!(res.status, 422, "{t:?}: {}", res.text());
    }
    // `; charset=utf-8` is fine, the case of the type too.
    let res = c
        .patch_raw(br#"{"lang":"ja"}"#, Some("Application/JSON; charset=utf-8"))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    // A body over 4 KiB.
    let mut big = br#"{"lang":"en","#.to_vec();
    big.resize(big.len() + 4 * 1024, b' ');
    big.extend_from_slice(br#""kind":"mcp"}"#);
    let res = c.patch_raw(&big, Some("application/json")).await;
    assert_eq!(res.status, 422, "{}", res.text());

    assert_eq!(c.prefs().await, j!({"lang": "ja"}));
    assert_eq!(std::fs::read(paths.prefs_json()).unwrap(), before);
}

/// The switch of the single-key shortcuts: `false` turns them off, `true`
/// on, `null` back to not saved (on); nothing but a boolean is taken. The
/// saved value reaches `GET` and the page's meta.
#[tokio::test]
async fn the_shortcuts_switch_is_saved_as_a_boolean() {
    let (_tmp, paths) = temp_home();
    let (_srv, c) = client(paths.clone()).await;
    let res = c.patch(&j!({"shortcuts": false})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res), j!({"shortcuts": false}));
    assert_eq!(c.prefs().await, j!({"shortcuts": false}));
    assert_eq!(file(&paths), j!({"version": 1, "shortcuts": false}));
    let page = c.get("/").await.text();
    assert!(
        page.contains("<meta name=\"acm-prefs\" content=\"{&quot;shortcuts&quot;:false}\">"),
        "{page}"
    );

    for bad in [
        j!({"shortcuts": "false"}),
        j!({"shortcuts": 0}),
        j!({"shortcuts": 1}),
        j!({"shortcuts": {}}),
        j!({"shortcuts": [false]}),
        j!({"shortcuts": true, "keys": false}),
    ] {
        let res = c.patch(&bad).await;
        assert_eq!(res.status, 422, "{bad}: {}", res.text());
        assert_eq!(json(&res)["error"], "bad_request", "{bad}");
    }
    assert_eq!(c.prefs().await, j!({"shortcuts": false}), "refused whole");

    let res = c.patch(&j!({"shortcuts": true, "lang": "en"})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res), j!({"lang": "en", "shortcuts": true}));
    assert_eq!(file(&paths)["shortcuts"], true);

    let res = c.patch(&j!({"shortcuts": null})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    assert_eq!(json(&res), j!({"lang": "en"}));
    assert_eq!(c.prefs().await, j!({"lang": "en"}));
    assert_eq!(file(&paths), j!({"version": 1, "lang": "en"}));
    let page = c.get("/").await.text();
    assert!(
        page.contains("<meta name=\"acm-prefs\" content=\"{&quot;lang&quot;:&quot;en&quot;}\">"),
        "not saved: not in the meta: {page}"
    );

    // The next start reads a saved `false`.
    let res = c.patch(&j!({"shortcuts": false})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let (_srv, c) = client(paths.clone()).await;
    assert_eq!(c.prefs().await, j!({"lang": "en", "shortcuts": false}));
}

/// The change sits behind the same guard as every other API.
#[tokio::test]
async fn changes_sit_behind_the_guard() {
    let (_tmp, paths) = temp_home();
    let (_srv, c) = client(paths.clone()).await;
    let port = c.port;
    // The guard answers before the body is read, so these carry none (a
    // body left unread makes Windows reset the connection).
    let req = Request::new("PATCH", "/api/prefs", port)
        .header("Origin", format!("http://127.0.0.1:{port}"))
        .header("Content-Type", "application/json");
    let res = send(port, req).await;
    assert_eq!(res.status, 401, "{}", res.text());
    assert_eq!(json(&res)["error"], "unauthorized");
    let req = Request::new("PATCH", "/api/prefs", port)
        .header("Cookie", c.cookie.clone())
        .header("Origin", "http://evil.example")
        .header("Content-Type", "application/json");
    let res = send(port, req).await;
    assert_eq!(res.status, 403, "{}", res.text());
    assert_eq!(json(&res)["error"], "forbidden_origin");
    let req = Request::new("PATCH", "/api/prefs", port)
        .header("Cookie", c.cookie.clone())
        .header("Sec-Fetch-Site", "cross-site")
        .header("Content-Type", "application/json");
    let res = send(port, req).await;
    assert_eq!(res.status, 403, "{}", res.text());
    // Reading needs the session too.
    let res = send(port, Request::new("GET", "/api/prefs", port)).await;
    assert_eq!(res.status, 401);
    assert!(!paths.state_dir().exists());
}

/// A client that hangs up while its change is being saved (the browser
/// exiting during a `pagehide` save) does not part the file from the
/// memory: what `GET` answers is what the file holds, and the next change
/// builds on it.
#[tokio::test]
async fn a_change_from_a_client_that_hangs_up_reaches_the_memory_too() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use tokio::io::AsyncWriteExt;

    let (_tmp, paths) = temp_home();
    // The first save waits (off the async thread) until the client is gone.
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let first = AtomicBool::new(true);
    let hook: server::BeforePrefsSave = Arc::new(move || {
        if first.swap(false, Ordering::SeqCst) {
            let _ = started_tx.send(());
            let _ = release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10));
        }
    });
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let srv = server::start_with_options(
        listener,
        RELAUNCH_SECRET.into(),
        LONG,
        paths.clone(),
        Policy::deny_all(),
        server::Options {
            before_prefs_save: Some(hook),
            ..server::Options::default()
        },
    )
    .await
    .unwrap();
    let port = srv.port;
    let c = Client {
        port,
        cookie: login(port, &srv.initial_code).await,
    };

    let body = serde_json::to_vec(&j!({"sort": "name"})).unwrap();
    let head = format!(
        "PATCH /api/prefs HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n\r\n",
        cookie = c.cookie,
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
        .expect("the save starts");
    // Half-closes and goes away without reading the answer; the server
    // drops the request on the end of the input.
    s.shutdown().await.unwrap();
    drop(s);
    tokio::time::sleep(Duration::from_millis(100)).await;
    release_tx.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert_eq!(file(&paths)["sort"], "name", "the save ran to its end");
    assert_eq!(c.prefs().await, j!({"sort": "name"}), "the memory follows");
    // The next change keeps it on the disk too.
    let res = c.patch(&j!({"lang": "en"})).await;
    assert_eq!(res.status, 200, "{}", res.text());
    let all = j!({"sort": "name", "lang": "en"});
    assert_eq!(json(&res), all);
    let saved = file(&paths);
    assert_eq!(
        (&saved["sort"], &saved["lang"]),
        (&all["sort"], &all["lang"])
    );
    assert_eq!(names(&paths.state_dir()), ["prefs.json"]);
}

/// A file that cannot be written changes nothing, not even the memory.
#[tokio::test]
async fn a_failed_save_changes_nothing() {
    let (_tmp, paths) = temp_home();
    // `~/.acm` is a file: the folder cannot be made.
    std::fs::write(paths.state_dir(), b"not a folder").unwrap();
    let (_srv, c) = client(paths.clone()).await;
    let res = c.patch(&j!({"lang": "en"})).await;
    assert_eq!(res.status, 500, "{}", res.text());
    let v = json(&res);
    assert_eq!(v["error"], "io");
    for l in ["ja", "en"] {
        assert!(
            v["message"][l]
                .as_str()
                .unwrap()
                .contains("~/.acm/prefs.json"),
            "{v}"
        );
    }
    assert!(!v["lines"].as_array().unwrap().is_empty());
    assert_eq!(c.prefs().await, j!({}));
    assert!(!c.get("/").await.text().contains("data-acm-lang"));
}

#[tokio::test]
async fn the_index_carries_the_saved_preferences() {
    let (_tmp, paths) = temp_home();
    let (_srv, c) = client(paths.clone()).await;
    let res = c.get("/").await;
    assert_eq!(res.status, 200);
    // The meta is not a script: the policy stays as it was once something
    // is saved. (Compared with itself, not with a fixed string: a local
    // filtering proxy may add its own hosts to the policy.)
    let csp = res.header("content-security-policy").unwrap().to_string();
    assert!(csp.contains("default-src 'self'"), "{csp}");
    let text = res.text();
    assert!(text.contains("<html lang=\"ja\">"), "{text}");
    assert!(!text.contains("data-acm-lang"), "{text}");

    let res = c
        .patch(&j!({"lang": "en", "kind": "mcp", "marketSort": {"plugin": "installs"}}))
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    for path in ["/", "/index.html", "/some/spa/route"] {
        let res = c.get(path).await;
        assert_eq!(res.status, 200, "{path}");
        assert_eq!(res.header("content-type"), Some("text/html; charset=utf-8"));
        assert_eq!(res.header("cache-control"), Some("no-store"));
        assert_eq!(
            res.header("content-security-policy"),
            Some(csp.as_str()),
            "{path}"
        );
        let text = res.text();
        assert!(
            text.contains("<html lang=\"en\" data-acm-lang=\"en\">"),
            "{path}: {text}"
        );
        assert!(
            text.contains(
                "<meta name=\"acm-prefs\" content=\"{&quot;lang&quot;:&quot;en&quot;,&quot;kind&quot;:&quot;mcp&quot;,&quot;marketSort&quot;:{&quot;plugin&quot;:&quot;installs&quot;}}\">"
            ),
            "{path}: {text}"
        );
    }
}

/// A hand-edited file cannot put anything into the page: values outside
/// their set are dropped when the file is read.
#[tokio::test]
async fn a_hand_edited_file_injects_nothing() {
    let (_tmp, paths) = temp_home();
    write_prefs(
        &paths,
        r#"{"lang":"<script>","kind":"\"><script>","x":"<script>alert(1)</script>"}"#,
    );
    let (_srv, c) = client(paths.clone()).await;
    let text = c.get("/").await.text();
    assert!(text.contains("<html lang=\"ja\">"), "{text}");
    assert!(!text.contains("data-acm-lang"), "{text}");
    assert!(
        text.contains("<meta name=\"acm-prefs\" content=\"{}\">"),
        "{text}"
    );
    assert!(!text.contains("<script>"), "{text}");
    assert!(!text.contains("alert"), "{text}");
    assert_eq!(c.prefs().await, j!({}));
}

#[tokio::test]
async fn a_broken_file_starts_with_the_defaults() {
    for broken in ["{oops", "[]", "\"en\"", ""] {
        let (_tmp, paths) = temp_home();
        write_prefs(&paths, broken);
        let (_srv, c) = client(paths.clone()).await;
        assert_eq!(c.prefs().await, j!({}), "{broken:?}");
        let res = c.patch(&j!({"sort": "state"})).await;
        assert_eq!(res.status, 200, "{broken:?}: {}", res.text());
        assert_eq!(file(&paths), j!({"version": 1, "sort": "state"}));
    }
}

/// The pages and plain-text answers outside the API: the saved language,
/// else the browser's, else Japanese.
#[tokio::test]
async fn answers_outside_the_api_follow_the_language() {
    // Nothing saved: the browser's language.
    let (_tmp, paths) = temp_home();
    let srv = start_with_home(LONG, paths.clone()).await;
    let port = srv.port;
    let en = |path: &'static str| {
        Request::new("GET", path, port).header("Accept-Language", "en-US,en;q=0.9,ja;q=0.8")
    };
    let res = send(port, en("/")).await;
    assert_eq!(res.status, 401);
    let text = res.text();
    assert!(text.contains("<html lang=\"en\">"), "{text}");
    assert!(text.contains("launch acm.exe again"), "{text}");
    let res = send(
        port,
        Request::new("GET", "/", port).header("Accept-Language", "ja-JP"),
    )
    .await;
    assert!(res.text().contains("acm.exe をもう一度起動してください"));
    let res = send(port, Request::new("GET", "/", port)).await;
    assert!(
        res.text().contains("<html lang=\"ja\">"),
        "no header: Japanese"
    );
    let res = send(port, en("/assets/missing.js")).await;
    assert_eq!(res.status, 404);
    assert_eq!(res.text(), "Not found");
    assert!(
        res.header("content-type")
            .unwrap()
            .starts_with("text/plain")
    );
    let res = send(port, en("/a/../x")).await;
    assert!(res.status == 404 || res.status == 400, "{}", res.status);
    let res = send(
        port,
        Request::new("POST", "/", port).header("Accept-Language", "en"),
    )
    .await;
    assert_eq!(res.status, 405);
    assert_eq!(res.text(), "Method not allowed");
    let res = send(port, en("/").host(Some("evil.example:80"))).await;
    assert_eq!(res.status, 421);
    assert_eq!(res.text(), "The Host header is not valid");
    let code = format!("/?code={}", "0".repeat(32));
    let res = send(
        port,
        Request::new("GET", &code, port).header("Accept-Language", "en"),
    )
    .await;
    assert_eq!(res.status, 403);
    assert!(res.text().contains("Cannot connect to acm"));

    // Saved Japanese wins over an English browser.
    let (_tmp, paths) = temp_home();
    write_prefs(&paths, r#"{"lang":"ja"}"#);
    let srv = start_with_home(LONG, paths).await;
    let port = srv.port;
    let ja = |method: &'static str, path: &'static str| {
        Request::new(method, path, port).header("Accept-Language", "en-US")
    };
    let res = send(port, ja("GET", "/")).await;
    assert_eq!(res.status, 401);
    let text = res.text();
    assert!(text.contains("<html lang=\"ja\">"), "{text}");
    assert!(
        text.contains("acm.exe をもう一度起動してください"),
        "{text}"
    );
    assert_eq!(
        send(port, ja("GET", "/x.js")).await.text(),
        "見つかりません"
    );
    assert_eq!(
        send(port, ja("POST", "/")).await.text(),
        "許可されていないメソッドです"
    );
    assert_eq!(
        send(port, ja("GET", "/").host(Some("evil.example:80")))
            .await
            .text(),
        "Host ヘッダーが不正です"
    );

    // Saved English wins over no header at all.
    let (_tmp, paths) = temp_home();
    write_prefs(&paths, r#"{"lang":"en"}"#);
    let srv = start_with_home(LONG, paths).await;
    let port = srv.port;
    let res = send(port, Request::new("GET", "/", port)).await;
    assert!(res.text().contains("<html lang=\"en\">"));
    // The API's own answers carry both languages, whatever is saved.
    let res = send(port, Request::new("GET", "/api/health", port)).await;
    assert_eq!(res.status, 401);
    let v = json(&res);
    assert_eq!(
        v["message"]["ja"],
        "セッションがありません。acm をもう一度起動してください。"
    );
    assert_eq!(v["message"]["en"], "There is no session. Launch acm again.");
}
