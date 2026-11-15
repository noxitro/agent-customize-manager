//! The client ignores proxies from the environment (its own test binary,
//! because it changes the process environment).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use acm_core::market::net::{Fetch, FetchOutcome, FetchRequest, HttpFetcher, Policy};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A server that answers 200 and counts the requests it got.
async fn counting_server() -> (u16, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(Mutex::new(0usize));
    let h = hits.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let h = h.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await;
                *h.lock().unwrap() += 1;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok",
                    )
                    .await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (port, hits)
}

#[tokio::test]
async fn proxies_from_the_environment_are_not_used() {
    let (target, target_hits) = counting_server().await;
    let (proxy, proxy_hits) = counting_server().await;
    let proxy_url = format!("http://127.0.0.1:{proxy}");
    for k in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        // SAFETY: this test binary has a single test, so no other thread
        // reads the environment meanwhile.
        unsafe { std::env::set_var(k, &proxy_url) };
    }
    for k in ["NO_PROXY", "no_proxy"] {
        // SAFETY: as above.
        unsafe { std::env::remove_var(k) };
    }
    let f = HttpFetcher::with_limits(
        Policy::loopback_for_tests(target),
        1024,
        Duration::from_secs(5),
    )
    .unwrap();
    let got = f
        .get(FetchRequest::new(format!("http://127.0.0.1:{target}/x")))
        .await
        .unwrap();
    assert!(matches!(got, FetchOutcome::Fresh { body, .. } if body == b"ok"));
    assert_eq!(*target_hits.lock().unwrap(), 1);
    assert_eq!(*proxy_hits.lock().unwrap(), 0);
}
