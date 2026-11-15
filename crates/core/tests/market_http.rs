//! The real HTTP client against a local server (no outside network): the
//! allow-list, redirects, the size limit, ETag / 304 and the timeout.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use acm_core::market::net::{
    Fetch, FetchError, FetchOutcome, FetchRequest, HttpFetcher, Policy, USER_AGENT,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What the server answers: raw HTTP response bytes for (path, headers), or
/// `None` to never answer.
type Handler = Arc<dyn Fn(&str, &str) -> Option<Vec<u8>> + Send + Sync>;

struct Server {
    port: u16,
    /// Raw request heads received.
    seen: Arc<Mutex<Vec<String>>>,
}

async fn serve(handler: Handler) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let handler = handler.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).into_owned();
                log.lock().unwrap().push(head.clone());
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                match handler(&path, &head) {
                    Some(res) => {
                        let _ = sock.write_all(&res).await;
                        let _ = sock.shutdown().await;
                    }
                    None => tokio::time::sleep(Duration::from_secs(30)).await,
                }
            });
        }
    });
    Server { port, seen }
}

fn response(status: &str, headers: &[(&str, String)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

fn fetcher(port: u16) -> HttpFetcher {
    HttpFetcher::with_limits(
        Policy::loopback_for_tests(port),
        1024,
        Duration::from_secs(2),
    )
    .unwrap()
}

fn url(port: u16, path: &str) -> String {
    format!("http://127.0.0.1:{port}{path}")
}

#[tokio::test]
async fn refuses_hosts_outside_the_list_without_connecting() {
    let f = HttpFetcher::new(Policy::production()).unwrap();
    for u in [
        "https://example.com/",
        "http://registry.modelcontextprotocol.io/v0.1/servers",
        "https://api.github.com:444/",
        "https://token@api.github.com/",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "not a url",
    ] {
        assert_eq!(
            f.get(FetchRequest::new(u)).await,
            Err(FetchError::NotAllowed),
            "{u}"
        );
    }
    // The test policy allows one local port only.
    let s = serve(Arc::new(|_, _| Some(response("200 OK", &[], b"{}")))).await;
    let other = HttpFetcher::new(Policy::loopback_for_tests(s.port + 1)).unwrap();
    assert_eq!(
        other.get(FetchRequest::new(url(s.port, "/"))).await,
        Err(FetchError::NotAllowed)
    );
    assert!(s.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn sends_a_generic_user_agent_and_no_credentials() {
    let s = serve(Arc::new(|_, _| {
        Some(response("200 OK", &[("ETag", "\"v1\"".into())], b"hello"))
    }))
    .await;
    let got = fetcher(s.port)
        .get(FetchRequest::new(url(s.port, "/x")))
        .await
        .unwrap();
    assert_eq!(
        got,
        FetchOutcome::Fresh {
            body: b"hello".to_vec(),
            etag: Some("\"v1\"".into()),
            last_modified: None
        }
    );
    let head = s.seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(head.contains(&format!("user-agent: {}", USER_AGENT.to_ascii_lowercase())));
    for h in ["authorization:", "cookie:", "referer:"] {
        assert!(!head.contains(h), "{head}");
    }
}

#[tokio::test]
async fn etag_gives_304_not_modified() {
    let s = serve(Arc::new(|_, head| {
        if head.to_ascii_lowercase().contains("if-none-match: \"v1\"") {
            Some(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_vec())
        } else {
            Some(response("200 OK", &[("ETag", "\"v1\"".into())], b"body"))
        }
    }))
    .await;
    let f = fetcher(s.port);
    let mut req = FetchRequest::new(url(s.port, "/x"));
    req.etag = Some("\"v1\"".into());
    assert_eq!(f.get(req).await, Ok(FetchOutcome::NotModified));
}

#[tokio::test]
async fn redirects_only_within_the_list() {
    let s = serve(Arc::new(move |path, head| {
        let port = head
            .lines()
            .find_map(|l| {
                l.strip_prefix("host: 127.0.0.1:")
                    .or_else(|| l.strip_prefix("Host: 127.0.0.1:"))
            })
            .unwrap_or("0")
            .trim()
            .to_string();
        match path {
            "/inside" => Some(response(
                "302 Found",
                &[("Location", format!("http://127.0.0.1:{port}/final"))],
                b"",
            )),
            "/final" => Some(response("200 OK", &[], b"done")),
            "/outside" => Some(response(
                "302 Found",
                &[("Location", "https://evil.example/steal".into())],
                b"",
            )),
            "/other-port" => Some(response(
                "301 Moved",
                &[("Location", "http://127.0.0.1:1/".into())],
                b"",
            )),
            "/scheme" => Some(response(
                "302 Found",
                &[("Location", "file:///C:/Windows/win.ini".into())],
                b"",
            )),
            "/loop" => Some(response("302 Found", &[("Location", "/loop".into())], b"")),
            // /hop/N redirects N more times, then answers.
            p if p.starts_with("/hop/") => {
                let n: u32 = p[5..].parse().unwrap_or(0);
                if n == 0 {
                    Some(response("200 OK", &[], b"arrived"))
                } else {
                    Some(response(
                        "302 Found",
                        &[("Location", format!("/hop/{}", n - 1))],
                        b"",
                    ))
                }
            }
            _ => Some(response("404 Not Found", &[], b"")),
        }
    }))
    .await;
    let f = fetcher(s.port);
    let get = |p: &str| f.get(FetchRequest::new(url(s.port, p)));
    assert!(
        matches!(get("/inside").await, Ok(FetchOutcome::Fresh { body, .. }) if body == b"done")
    );
    for p in ["/outside", "/other-port", "/scheme", "/loop"] {
        assert_eq!(get(p).await, Err(FetchError::Redirect), "{p}");
    }
    assert_eq!(get("/missing").await, Err(FetchError::NotFound));
    // Exactly MAX_REDIRECTS (5) are followed; the 6th is refused.
    assert!(
        matches!(get("/hop/5").await, Ok(FetchOutcome::Fresh { body, .. }) if body == b"arrived")
    );
    assert_eq!(get("/hop/6").await, Err(FetchError::Redirect));
}

#[tokio::test]
async fn stops_reading_past_the_size_limit() {
    let s = serve(Arc::new(|path, _| match path {
        // Declared too large.
        "/declared" => Some(response("200 OK", &[], &vec![b'a'; 2048])),
        // No length: read until the limit is passed.
        "/streamed" => {
            let mut r =
                b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n"
                    .to_vec();
            for _ in 0..4 {
                r.extend_from_slice(b"200\r\n");
                r.extend_from_slice(&[b'b'; 512]);
                r.extend_from_slice(b"\r\n");
            }
            r.extend_from_slice(b"0\r\n\r\n");
            Some(r)
        }
        _ => Some(response("200 OK", &[], &[b'c'; 1024])),
    }))
    .await;
    let f = fetcher(s.port);
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/declared"))).await,
        Err(FetchError::TooLarge)
    );
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/streamed"))).await,
        Err(FetchError::TooLarge)
    );
    // Exactly at the limit is fine.
    assert!(f.get(FetchRequest::new(url(s.port, "/ok"))).await.is_ok());
}

#[tokio::test]
async fn gives_up_after_the_timeout() {
    let s = serve(Arc::new(|_, _| None)).await;
    let f = HttpFetcher::with_limits(
        Policy::loopback_for_tests(s.port),
        1024,
        Duration::from_millis(300),
    )
    .unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/slow"))).await,
        Err(FetchError::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn rate_limits_and_errors_are_named() {
    let s = serve(Arc::new(|path, _| match path {
        "/403" => Some(response("403 Forbidden", &[], b"")),
        "/429" => Some(response("429 Too Many Requests", &[], b"")),
        _ => Some(response("500 Internal Server Error", &[], b"")),
    }))
    .await;
    let f = fetcher(s.port);
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/403"))).await,
        Err(FetchError::RateLimited(403))
    );
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/429"))).await,
        Err(FetchError::RateLimited(429))
    );
    assert_eq!(
        f.get(FetchRequest::new(url(s.port, "/500"))).await,
        Err(FetchError::Status(500))
    );
}
