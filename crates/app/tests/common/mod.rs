//! Shared helpers for the integration tests.
#![allow(dead_code)]

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use acm_app::rawhttp::{self, Request, Response};
use acm_app::server::{self, RunningServer};
use acm_core::market::net::Policy;
use acm_core::paths::Paths;
use tokio::net::TcpListener;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const RELAUNCH_SECRET: &str = "test-relaunch-secret-0123456789abcdef";

/// The home of [`start`]: a directory that does not exist, shared by every
/// test that uses it. Nothing may write there (a test that saves
/// something, such as the preferences, uses a home of its own).
pub fn absent_home() -> PathBuf {
    std::env::temp_dir().join("acm-test-home-that-does-not-exist")
}

/// Starts an in-process server on a random 127.0.0.1 port. Its home is a
/// directory that does not exist (the scan only reads, so it stays absent).
pub async fn start(idle: Duration) -> RunningServer {
    start_with_home(idle, Paths::from_home(absent_home())).await
}

/// Starts an in-process server that scans `paths`. The marketplace may not
/// reach any host (tests never use the network).
pub async fn start_with_home(idle: Duration, paths: Paths) -> RunningServer {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    server::start_with_policy(
        listener,
        RELAUNCH_SECRET.to_string(),
        idle,
        paths,
        Policy::deny_all(),
    )
    .await
    .unwrap()
}

pub async fn send(port: u16, req: Request<'_>) -> Response {
    rawhttp::send(port, &req, TIMEOUT).await.unwrap()
}

/// Redeems `code` and returns the `name=value` part of the session cookie.
pub async fn login(port: u16, code: &str) -> String {
    let path = format!("/?code={code}");
    let res = send(port, Request::new("GET", &path, port)).await;
    assert_eq!(res.status, 303, "code exchange: {}", res.text());
    let set_cookie = res.header("set-cookie").expect("Set-Cookie");
    set_cookie.split(';').next().unwrap().trim().to_string()
}

pub fn json(res: &Response) -> serde_json::Value {
    serde_json::from_slice(&res.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", res.text()))
}
