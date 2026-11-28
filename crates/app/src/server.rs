//! HTTP server: routing, the request guard, static UI and the API.
//!
//! Every request goes through [`guard`] in this order:
//! 1. `Host` must be `127.0.0.1:<port>` or `localhost:<port>` (else 421);
//! 2. for `/api/*`: `Origin`, when present, must be this server's origin and
//!    `Sec-Fetch-Site`, when present, must be `same-origin` or `none` (else 403);
//! 3. for `/api/*`: a valid session cookie (else 401). The internal relaunch
//!    endpoint uses the relaunch secret instead of the cookie.
//!
//! Static files are served without a session, but the index page (and SPA
//! fallback) requires either a session cookie or a one-time code.
//!
//! The marketplace endpoints (`/api/market*`) are the only ones that reach the
//! network, and only when the Browse screen asks (opening it, "refresh", or
//! opening a skill's detail). Nothing is fetched at start-up.
//!
//! Writes (P4a) go through three steps, all inside the same guard:
//! `POST /api/plans` (or `POST /api/backups/{id}/restore-plan`) makes a plan
//! from the files as they are and returns its diff; `POST /api/plans/{id}/apply`
//! with the plan's digest applies it (one at a time, with a backup). The
//! server stops only after a write in progress has finished.
//!
//! What the screen remembers between runs (`~/.acm/prefs.json`, see
//! [`crate::prefs`]) is read once at start-up and kept in memory:
//! `GET /api/prefs` answers from memory (it never touches the disk) and
//! `PATCH /api/prefs` merges the keys sent, writes the file, then updates
//! the memory. The index page carries the saved language and preferences
//! (`inject_prefs`), so the first paint is already in the saved language.
//!
//! Sentences of the API are in both languages (the screen picks one). The
//! few answers outside it (the pages without a session and the plain-text
//! errors) are in one language: the saved one, else the browser's
//! (`Accept-Language`), else Japanese (`page_lang`).

use std::collections::HashMap;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{any, get, post};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use acm_core::market::model::MarketResponse;
use acm_core::market::net::{HttpFetcher, Policy};
use acm_core::market::{self};
use acm_core::model::AssetsResponse;
use acm_core::paths::Paths;
use acm_core::safefs::ReadError;
use acm_core::scan::{self, util::is_asset_id};
use acm_core::text;
use acm_core::text::{Describe, Lang, Problem, Text};
use acm_core::write::display::{self, PlanView};
use acm_core::write::engine::{self, Hooks, Plan};
use acm_core::write::toggle::{self, PlanError, Request as ToggleRequest};

use crate::auth::{Auth, RandomError, ct_eq};
use crate::prefs::{self, Prefs, PrefsFile};

/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "acm_session";
/// Header carrying the relaunch secret on `/api/internal/launch-code`.
pub const RELAUNCH_HEADER: &str = "x-acm-relaunch-secret";
/// Path of the internal relaunch endpoint.
pub const LAUNCH_CODE_PATH: &str = "/api/internal/launch-code";

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(rust_embed::Embed)]
#[cfg_attr(acm_ui_built, folder = "../../ui/dist")]
#[cfg_attr(not(acm_ui_built), folder = "$OUT_DIR/ui-placeholder")]
struct Ui;

/// How long a scan result may be reused to resolve a content request.
const SCAN_REUSE: Duration = Duration::from_secs(10 * 60);

/// How long a plan waits for its approval.
pub const PLAN_TTL: Duration = Duration::from_secs(15 * 60);

/// Plans kept waiting at most (the oldest go first).
pub const MAX_PLANS: usize = 32;

/// Shared server state.
pub struct AppState {
    port: u16,
    paths: Paths,
    /// Last scan result, used to resolve `GET /api/assets/{id}/content`.
    last_scan: Mutex<Option<(Instant, Arc<AssetsResponse>)>>,
    /// Network client of the marketplace (built without connecting).
    fetcher: Option<HttpFetcher>,
    /// Last marketplace listing; also serialises loads and refreshes.
    market: tokio::sync::Mutex<Option<Arc<MarketResponse>>>,
    /// Plans waiting for approval, by id.
    plans: Mutex<HashMap<String, (Instant, Arc<Plan>)>>,
    /// Held while a plan is applied: one write at a time, and shutdown
    /// (by the button or the idle timer) waits for it. Held until the
    /// write is over even when the client hangs up ([`apply_locked`]).
    write_lock: tokio::sync::Mutex<()>,
    /// Test seam passed to every application.
    hooks: Arc<Hooks>,
    /// How long a plan waits for its approval ([`PLAN_TTL`]).
    plan_ttl: Duration,
    /// `~/.acm/prefs.json` as last read or saved. Held while a change is
    /// saved, so changes go to the disk one at a time (not `write_lock`:
    /// the idle shutdown waits for that one).
    prefs: tokio::sync::Mutex<PrefsFile>,
    /// Test seam run before each save of the preferences.
    before_prefs_save: Option<BeforePrefsSave>,
    relaunch_secret: String,
    auth: Mutex<Auth>,
    last_activity: Mutex<Instant>,
    shutdown_tx: watch::Sender<bool>,
}

impl AppState {
    fn auth(&self) -> MutexGuard<'_, Auth> {
        // A poisoned lock means a panic while holding it; the data (a list of
        // tokens) is still consistent, so keep serving rather than failing open.
        self.auth.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn touch(&self) {
        *self.last_activity.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    fn last_activity(&self) -> Instant {
        *self.last_activity.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks the server to stop gracefully.
    pub fn request_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Receiver that flips to `true` once shutdown has been requested.
    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Issues a new one-time launch code.
    pub fn issue_code(&self) -> Result<String, RandomError> {
        self.auth().issue_code()
    }

    /// Runs a fresh scan (off the async thread) and remembers it.
    async fn scan(self: &Arc<Self>) -> Result<Arc<AssetsResponse>, tokio::task::JoinError> {
        let paths = self.paths.clone();
        let started = Instant::now();
        let result = Arc::new(tokio::task::spawn_blocking(move || scan::scan(&paths)).await?);
        log::info!(
            "資産を走査しました({} 件、{} ms)",
            result.assets.len(),
            started.elapsed().as_millis()
        );
        *self.last_scan.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), result.clone()));
        Ok(result)
    }

    /// The remembered scan if it is recent enough.
    fn recent_scan(&self) -> Option<Arc<AssetsResponse>> {
        let guard = self.last_scan.lock().unwrap_or_else(|e| e.into_inner());
        let (at, scan) = guard.as_ref()?;
        (at.elapsed() < SCAN_REUSE).then(|| scan.clone())
    }

    fn forget_scan(&self) {
        *self.last_scan.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn keep_plan(&self, plan: Plan) -> Arc<Plan> {
        let plan = Arc::new(plan);
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.retain(|_, (at, _)| at.elapsed() < self.plan_ttl);
        while plans.len() >= MAX_PLANS {
            let Some(oldest) = plans
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            plans.remove(&oldest);
        }
        plans.insert(plan.id.clone(), (Instant::now(), plan.clone()));
        plan
    }

    /// Takes the plan out (one use, whatever happens next). `None` when it
    /// is unknown, already used or expired.
    fn take_plan(&self, id: &str) -> Option<Arc<Plan>> {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let (at, plan) = plans.remove(id)?;
        (at.elapsed() < self.plan_ttl).then_some(plan)
    }

    fn has_session(&self, headers: &HeaderMap) -> bool {
        let auth = self.auth();
        session_cookies(headers).any(|t| auth.is_session(t))
    }
}

/// Handle to a running server.
pub struct RunningServer {
    pub port: u16,
    /// One-time code for the first browser launch.
    pub initial_code: String,
    pub state: Arc<AppState>,
    join: JoinHandle<std::io::Result<()>>,
}

impl RunningServer {
    /// Waits until the server has stopped.
    pub async fn wait(self) -> std::io::Result<()> {
        match self.join.await {
            Ok(r) => r,
            Err(e) => Err(std::io::Error::other(e)),
        }
    }

    /// Requests a graceful shutdown.
    pub fn shutdown(&self) {
        self.state.request_shutdown();
    }
}

/// Starts serving on `listener` (which must be bound to 127.0.0.1). `paths`
/// is the home the asset scan reads.
pub async fn start(
    listener: TcpListener,
    relaunch_secret: String,
    idle_timeout: Duration,
    paths: Paths,
) -> std::io::Result<RunningServer> {
    start_with_policy(
        listener,
        relaunch_secret,
        idle_timeout,
        paths,
        Policy::production(),
    )
    .await
}

/// [`start`] with the marketplace's network policy (tests pass
/// [`Policy::deny_all`] to stay offline).
pub async fn start_with_policy(
    listener: TcpListener,
    relaunch_secret: String,
    idle_timeout: Duration,
    paths: Paths,
    policy: Policy,
) -> std::io::Result<RunningServer> {
    start_with_hooks(
        listener,
        relaunch_secret,
        idle_timeout,
        paths,
        policy,
        Hooks::default(),
    )
    .await
}

/// Runs right before `~/.acm/prefs.json` is written ([`Options`]).
#[doc(hidden)]
pub type BeforePrefsSave = Arc<dyn Fn() + Send + Sync>;

/// Test seams of the write API and the preferences.
#[doc(hidden)]
pub struct Options {
    /// Write hooks (a disk that changes a file behind acm's back, ...).
    pub hooks: Hooks,
    pub plan_ttl: Duration,
    /// Runs (off the async thread) before each save of the preferences.
    pub before_prefs_save: Option<BeforePrefsSave>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hooks: Hooks::default(),
            plan_ttl: PLAN_TTL,
            before_prefs_save: None,
        }
    }
}

/// [`start_with_policy`] with write hooks.
#[doc(hidden)]
pub async fn start_with_hooks(
    listener: TcpListener,
    relaunch_secret: String,
    idle_timeout: Duration,
    paths: Paths,
    policy: Policy,
    hooks: Hooks,
) -> std::io::Result<RunningServer> {
    start_with_options(
        listener,
        relaunch_secret,
        idle_timeout,
        paths,
        policy,
        Options {
            hooks,
            ..Options::default()
        },
    )
    .await
}

/// [`start_with_policy`] with the write API's test seams.
#[doc(hidden)]
pub async fn start_with_options(
    listener: TcpListener,
    relaunch_secret: String,
    idle_timeout: Duration,
    paths: Paths,
    policy: Policy,
    options: Options,
) -> std::io::Result<RunningServer> {
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        // The detail of a start failure, next to the OS's own error texts
        // (the start-up shows its heading in the user's language).
        return Err(std::io::Error::other(
            text!(
                "127.0.0.1 以外では待ち受けません",
                "acm listens on 127.0.0.1 only"
            )
            .ja(),
        ));
    }
    let port = addr.port();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let fetcher = HttpFetcher::new(policy)
        .inspect_err(|e| log::error!("マーケットの通信の準備に失敗しました: {e}"))
        .ok();
    let saved = prefs::load(&paths);
    let state = Arc::new(AppState {
        port,
        prefs: tokio::sync::Mutex::new(saved),
        before_prefs_save: options.before_prefs_save,
        paths,
        last_scan: Mutex::new(None),
        fetcher,
        market: tokio::sync::Mutex::new(None),
        plans: Mutex::new(HashMap::new()),
        write_lock: tokio::sync::Mutex::new(()),
        hooks: Arc::new(options.hooks),
        plan_ttl: options.plan_ttl,
        relaunch_secret,
        auth: Mutex::new(Auth::default()),
        last_activity: Mutex::new(Instant::now()),
        shutdown_tx,
    });
    let initial_code = state.issue_code().map_err(std::io::Error::other)?;

    tokio::spawn(idle_watch(state.clone(), idle_timeout));

    let app = router(state.clone());
    let join = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.wait_for(|stop| *stop).await;
            })
            .await
    });
    Ok(RunningServer {
        port,
        initial_code,
        state,
        join,
    })
}

async fn idle_watch(state: Arc<AppState>, idle: Duration) {
    let mut rx = state.shutdown_tx.subscribe();
    loop {
        // A huge `idle` cannot be represented as an Instant: then never stop.
        let Some(deadline) = state.last_activity().checked_add(idle) else {
            let _ = rx.wait_for(|stop| *stop).await;
            return;
        };
        let slept = tokio::select! {
            _ = tokio::time::sleep_until(deadline.into()) => true,
            r = rx.wait_for(|stop| *stop) => {
                let _ = r.is_ok();
                false
            }
        };
        if !slept {
            return;
        }
        let expired = |state: &AppState| {
            state
                .last_activity()
                .checked_add(idle)
                .is_some_and(|d| d <= Instant::now())
        };
        if expired(&state) {
            // A write in progress finishes first (it counts as activity).
            let _writing = state.write_lock.lock().await;
            if !expired(&state) {
                continue;
            }
            log::info!("{} 秒間操作が無かったため停止します", idle.as_secs());
            state.request_shutdown();
            return;
        }
    }
}

fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/assets", get(assets))
        .route("/api/assets/{id}/content", get(asset_content))
        .route("/api/market", get(market_list))
        .route("/api/market/refresh", post(market_refresh))
        .route("/api/market/items/{id}", get(market_item))
        .route("/api/plans", post(create_plan))
        .route("/api/plans/{id}/apply", post(apply_plan))
        .route("/api/backups", get(backups))
        .route("/api/backups/{id}/restore-plan", post(restore_plan))
        .route("/api/prefs", get(get_prefs).patch(patch_prefs))
        .route("/api/shutdown", post(shutdown))
        .route(LAUNCH_CODE_PATH, post(launch_code))
        .route("/api", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
        .fallback(static_handler)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

fn is_api(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// The error body of every API: the code, the whole message and its parts
/// (`state`, `left`, `backup` and `backupDir`, `cliOutput`, `paths` and
/// `retryAt` only when they have a value). Sentences are
/// `{"ja": "…", "en": "…"}`.
fn problem_response(status: StatusCode, code: &str, p: &Problem) -> Response {
    let mut b = json!({ "error": code, "message": p.message(), "lines": p.lines });
    if let Some(s) = &p.state {
        b["state"] = json!(s);
    }
    if !p.left.is_empty() {
        b["left"] = json!(p.left);
    }
    if let Some(k) = &p.backup {
        b["backup"] = json!(k.text);
        b["backupDir"] = json!(k.dir);
    }
    if let Some(o) = &p.cli_output {
        b["cliOutput"] = json!(o);
    }
    if !p.paths.is_empty() {
        b["paths"] = json!(p.paths);
    }
    if let Some(t) = &p.retry_at {
        b["retryAt"] = json!(t);
    }
    (status, Json(b)).into_response()
}

/// An error of one sentence.
fn json_error(status: StatusCode, code: &str, t: Text) -> Response {
    problem_response(status, code, &Problem::line(t))
}

/// A plan or write error, with the status of its code.
fn describe_error(e: &impl Describe) -> Response {
    problem_response(write_status(e.code()), e.code(), &e.problem())
}

/// The `Host` value if it names this server, lower-cased.
fn valid_host(req: &Request, port: u16) -> Option<String> {
    let mut hosts = req.headers().get_all(header::HOST).iter();
    let host = hosts.next()?.to_str().ok()?.to_ascii_lowercase();
    if hosts.next().is_some() {
        return None;
    }
    let ok = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
    if !ok {
        return None;
    }
    // An absolute-form request target must agree with Host.
    if let Some(authority) = req.uri().authority()
        && !authority.as_str().eq_ignore_ascii_case(&host)
    {
        return None;
    }
    Some(host)
}

fn foreign_origin() -> Response {
    json_error(
        StatusCode::FORBIDDEN,
        "forbidden_origin",
        text!(
            "別のサイトからの要求は受け付けません",
            "acm does not accept requests from another site"
        ),
    )
}

async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let Some(host) = valid_host(&req, state.port) else {
        let lang = page_lang(&state, req.headers()).await;
        return plain(
            StatusCode::MISDIRECTED_REQUEST,
            lang,
            text!("Host ヘッダーが不正です", "The Host header is not valid"),
        );
    };
    let path = req.uri().path();
    if !is_api(path) {
        return next.run(req).await;
    }

    let headers = req.headers();
    if let Some(origin) = headers.get(header::ORIGIN) {
        let expected = format!("http://{host}");
        if origin.as_bytes() != expected.as_bytes() {
            return foreign_origin();
        }
    }
    if let Some(site) = headers.get("sec-fetch-site") {
        let site = site.as_bytes();
        if site != b"same-origin" && site != b"none" {
            return foreign_origin();
        }
    }

    if path == LAUNCH_CODE_PATH {
        // Only another acm process uses this; browsers always send Origin on POST.
        if headers.contains_key(header::ORIGIN) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden",
                text!(
                    "受け付けられない要求です",
                    "acm does not accept this request"
                ),
            );
        }
        let ok = headers
            .get(RELAUNCH_HEADER)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| ct_eq(v, &state.relaunch_secret));
        if !ok {
            return json_error(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                text!("認証に失敗しました", "Authentication failed"),
            );
        }
    } else if !state.has_session(headers) {
        return json_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            text!(
                "セッションがありません。acm をもう一度起動してください",
                "There is no session. Launch acm again"
            ),
        );
    }
    state.touch();
    next.run(req).await
}

async fn security_headers(req: Request, next: Next) -> Response {
    let api = is_api(req.uri().path());
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

/// Values of every `acm_session` cookie in the request.
fn session_cookies(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            (name == SESSION_COOKIE).then_some(value)
        })
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "ok": true, "version": VERSION }))
}

/// Every request scans afresh (a full scan takes a few milliseconds), so
/// `?refresh=1` needs no special handling.
async fn assets(State(state): State<Arc<AppState>>) -> Response {
    match state.scan().await {
        Ok(result) => Json(&*result).into_response(),
        Err(e) => {
            log::error!("資産の走査が異常終了しました: {e}");
            scan_failed()
        }
    }
}

fn scan_failed() -> Response {
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        text!("資産を読み取れませんでした", "Could not read the assets"),
    )
}

fn content_not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        text!(
            "この資産には表示できる中身がありません",
            "This asset has no content to show"
        ),
    )
}

/// `GET /api/assets/{id}/content`: the file is looked up from a scan result by
/// id; the client never supplies a path.
async fn asset_content(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if !is_asset_id(&id) {
        return content_not_found();
    }
    let find = |scan: &AssetsResponse| scan.assets.iter().find(|a| a.id == id).cloned();
    let mut asset = state.recent_scan().and_then(|s| find(&s));
    if asset.is_none() {
        asset = match state.scan().await {
            Ok(s) => find(&s),
            Err(e) => {
                log::error!("資産の走査が異常終了しました: {e}");
                None
            }
        };
    }
    let Some(asset) = asset else {
        return content_not_found();
    };
    let paths = state.paths.clone();
    let read = tokio::task::spawn_blocking(move || acm_core::content::read(&paths, &asset)).await;
    match read {
        Ok(Ok(Some(content))) => Json(content).into_response(),
        Ok(Ok(None)) | Ok(Err(ReadError::NotFound)) => content_not_found(),
        Ok(Err(ReadError::Denied)) => json_error(
            StatusCode::FORBIDDEN,
            "forbidden",
            text!(
                "このファイルは読みません(認証情報の可能性があるため)",
                "acm does not read this file (it may hold credentials)"
            ),
        ),
        Ok(Err(_)) | Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            text!("ファイルを読めませんでした", "Could not read the file"),
        ),
    }
}

fn no_network() -> Response {
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        text!(
            "通信の準備ができなかったため、マーケットを読めません",
            "acm cannot read the marketplaces because it could not set up the network"
        ),
    )
}

/// Loads the listings (`force`: ignore the 24-hour reuse) and remembers them.
/// Loads are serialised, so a double click does not fetch twice.
async fn market_load(
    state: &Arc<AppState>,
    force: bool,
    held: &mut Option<Arc<MarketResponse>>,
) -> Result<Arc<MarketResponse>, Box<Response>> {
    let Some(fetcher) = &state.fetcher else {
        return Err(Box::new(no_network()));
    };
    let scan = state.scan().await.map_err(|e| {
        log::error!("資産の走査が異常終了しました: {e}");
        Box::new(scan_failed())
    })?;
    let started = Instant::now();
    let res = Arc::new(market::load(&state.paths, fetcher, &scan, SystemTime::now(), force).await);
    log::info!(
        "マーケットを読みました({} 件、{} ms{})",
        res.items.len(),
        started.elapsed().as_millis(),
        if force { "、手動の更新" } else { "" }
    );
    *held = Some(res.clone());
    Ok(res)
}

/// `GET /api/market`: every source's listings and status. Copies younger than
/// 24 hours are reused without the network.
async fn market_list(State(state): State<Arc<AppState>>) -> Response {
    let mut held = state.market.lock().await;
    match market_load(&state, false, &mut held).await {
        Ok(r) => Json(&*r).into_response(),
        Err(e) => *e,
    }
}

/// `POST /api/market/refresh`: like `GET /api/market`, but asks the network
/// again (conditionally) even within 24 hours.
async fn market_refresh(State(state): State<Arc<AppState>>) -> Response {
    let mut held = state.market.lock().await;
    match market_load(&state, true, &mut held).await {
        Ok(r) => Json(&*r).into_response(),
        Err(e) => *e,
    }
}

fn market_not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        text!(
            "この掲載は見つかりません。一覧を更新してください",
            "This listing was not found. Reload the list"
        ),
    )
}

/// `GET /api/market/items/{id}`: the on-demand part of one listing (a skill's
/// SKILL.md). The item is looked up by id; the client never supplies a URL.
async fn market_item(State(state): State<Arc<AppState>>, UrlPath(id): UrlPath<String>) -> Response {
    if !is_asset_id(&id) {
        return market_not_found();
    }
    let item = {
        let mut held = state.market.lock().await;
        let find = |r: &MarketResponse| r.items.iter().find(|i| i.id == id).cloned();
        match held.as_deref().and_then(find) {
            Some(i) => Some(i),
            None => match market_load(&state, false, &mut held).await {
                Ok(r) => find(&r),
                Err(e) => return *e,
            },
        }
    };
    let Some(item) = item else {
        return market_not_found();
    };
    let Some(fetcher) = &state.fetcher else {
        return no_network();
    };
    Json(market::detail(&state.paths, fetcher, &item, SystemTime::now()).await).into_response()
}

async fn shutdown(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    log::info!("画面からの終了要求を受け付けました");
    // A write in progress finishes first.
    let _writing = state.write_lock.lock().await;
    state.request_shutdown();
    Json(json!({ "ok": true }))
}

async fn launch_code(State(state): State<Arc<AppState>>) -> Response {
    match state.issue_code() {
        Ok(code) => {
            log::info!("再起動要求に応じて起動コードを発行しました");
            Json(json!({ "code": code })).into_response()
        }
        Err(e) => {
            log::error!("{e}");
            json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                text!(
                    "起動コードを発行できませんでした",
                    "Could not issue a launch code"
                ),
            )
        }
    }
}

// ---- preferences -----------------------------------------------------------

/// `GET /api/prefs`: the saved preferences (only the keys that are saved;
/// `{}` when nothing is). From memory: no disk, no folder.
async fn get_prefs(State(state): State<Arc<AppState>>) -> Response {
    let saved: Prefs = state.prefs.lock().await.prefs;
    Json(saved).into_response()
}

/// `true` when the request says its body is JSON.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
}

/// `PATCH /api/prefs` `{"lang": "en", "sort": null, …}`: merges the keys
/// sent into the saved preferences ([`prefs::parse_patch`]; `null` removes
/// a key) and answers with all of them. Anything this version does not
/// know refuses the whole change (422). The file is written before the
/// memory changes, so a failed write (500) changes nothing; a change that
/// changes nothing writes nothing. A change that reaches the file reaches
/// the memory too, even when the client hangs up before the answer
/// ([`save_prefs`] runs as a task of its own).
async fn patch_prefs(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // The whole body is read (even a large one) before answering: a body
    // left unread makes Windows reset the connection.
    if !is_json(&headers) || body.len() > prefs::MAX_PATCH_BYTES {
        return bad_request();
    }
    let Some(patch) = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .as_ref()
        .and_then(prefs::parse_patch)
    else {
        return bad_request();
    };
    // A client that hangs up drops this handler and the handle it awaits,
    // not the task: the save and the memory stay one step.
    match tokio::spawn(save_prefs(state.clone(), patch)).await {
        Ok(Ok(saved)) => Json(saved).into_response(),
        Ok(Err(SaveFailed::Io)) => {
            let home = acm_core::scan::util::Display::new(state.paths.home());
            json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "io",
                text!(
                    "画面の設定を {p} に保存できませんでした",
                    "Could not save the screen’s settings to {p}",
                    p = home.path(&state.paths.prefs_json()),
                ),
            )
        }
        Ok(Err(SaveFailed::Stopped)) | Err(_) => internal(),
    }
}

/// Why [`save_prefs`] changed nothing.
enum SaveFailed {
    /// The file could not be written.
    Io,
    /// The save stopped (a panic).
    Stopped,
}

/// Applies `patch` under the lock: writes the file, then the memory, and
/// returns all the saved preferences. The lock is held until both are
/// done, so changes go to the disk one at a time.
async fn save_prefs(state: Arc<AppState>, patch: prefs::Patch) -> Result<Prefs, SaveFailed> {
    let mut held = state.prefs.lock().await;
    let mut next = held.clone();
    next.prefs.apply(&patch);
    if next.prefs == held.prefs {
        return Ok(held.prefs);
    }
    let paths = state.paths.clone();
    let file = next.clone();
    let before = state.before_prefs_save.clone();
    let saved = tokio::task::spawn_blocking(move || {
        if let Some(f) = before {
            f();
        }
        prefs::save(&paths, &file)
    });
    match saved.await {
        Ok(Ok(())) => {
            log::info!("画面の設定を保存しました");
            *held = next;
            Ok(held.prefs)
        }
        Ok(Err(e)) => {
            log::error!("画面の設定を保存できませんでした: {e}");
            Err(SaveFailed::Io)
        }
        Err(_) => Err(SaveFailed::Stopped),
    }
}

// ---- writes ----------------------------------------------------------------

fn write_status(code: &str) -> StatusCode {
    match code {
        "not_found" | "plan_not_found" => StatusCode::NOT_FOUND,
        "stale" | "digest_mismatch" | "nothing_to_do" => StatusCode::CONFLICT,
        "denied" => StatusCode::FORBIDDEN,
        "not_switchable" | "parse" | "link" | "unsupported" | "bad_request" | "cli_not_found"
        | "cli_unsupported" => StatusCode::UNPROCESSABLE_ENTITY,
        "cli_failed" | "cli_unexpected" | "cli_timeout" => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn bad_request() -> Response {
    json_error(
        StatusCode::UNPROCESSABLE_ENTITY,
        "bad_request",
        text!("要求の形式が正しくありません", "The request is not valid"),
    )
}

fn internal() -> Response {
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        text!(
            "処理が異常終了しました",
            "The operation stopped unexpectedly"
        ),
    )
}

fn plan_response(state: &AppState, plan: Plan) -> Response {
    let plan = state.keep_plan(plan);
    let view: PlanView = display::view(&state.paths, &plan);
    log::info!(
        "計画を作りました({} 件のパス): {}",
        plan.changes.len(),
        plan.title.ja()
    );
    Json(view).into_response()
}

/// `POST /api/plans` `{assetId, enabled, harnesses?}`: a plan from a fresh scan.
async fn create_plan(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<ToggleRequest>(&body) else {
        return bad_request();
    };
    if !is_asset_id(&req.asset_id) {
        return describe_error(&PlanError::NotFound);
    }
    let paths = state.paths.clone();
    let made = tokio::task::spawn_blocking(move || {
        let scan = scan::scan(&paths);
        toggle::plan_toggle(&paths, &scan, &req)
    })
    .await;
    match made {
        Ok(Ok(plan)) => plan_response(&state, plan),
        Ok(Err(e)) => describe_error(&e),
        Err(_) => internal(),
    }
}

#[derive(serde::Deserialize)]
struct ApplyBody {
    digest: String,
}

/// `POST /api/plans/{id}/apply` `{digest}`: applies the approved plan.
async fn apply_plan(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
    body: Bytes,
) -> Response {
    let Ok(body) = serde_json::from_slice::<ApplyBody>(&body) else {
        return bad_request();
    };
    let Some(plan) = state.take_plan(&id) else {
        return json_error(
            StatusCode::NOT_FOUND,
            "plan_not_found",
            text!(
                "計画の期限が切れたか、すでに使われました。作り直してください",
                "The plan has expired or was already used. Check again"
            ),
        );
    };
    if !ct_eq(&body.digest, &plan.digest) {
        return json_error(
            StatusCode::CONFLICT,
            "digest_mismatch",
            text!(
                "確認した内容と計画が一致しません。作り直してください",
                "The plan does not match what was checked. Check again"
            ),
        );
    }
    // A client that hangs up drops this handler and the handle it awaits,
    // not the task: the lock stays held until the write is over.
    match tokio::spawn(apply_locked(state.clone(), plan)).await.ok().flatten() {
        Some(Ok(done)) => Json(json!({
            "ok": true,
            "backupId": done.backup_id,
            "backupDir": acm_core::scan::util::Display::new(state.paths.home()).path(&done.backup_dir),
        }))
        .into_response(),
        Some(Err(e)) => describe_error(&e),
        None => internal(),
    }
}

/// Applies `plan` under the write lock (off the async thread), then marks
/// the scan as old and the server as active. Runs as a task of its own
/// ([`apply_plan`]), so the lock, the write and what follows it are one
/// step that a client hanging up does not cut short: the next write and
/// the shutdown wait for the end of this one. `None` when the write
/// stopped (a panic).
async fn apply_locked(
    state: Arc<AppState>,
    plan: Arc<Plan>,
) -> Option<Result<engine::Applied, engine::WriteError>> {
    let _writing = state.write_lock.lock().await;
    let paths = state.paths.clone();
    let hooks = state.hooks.clone();
    let applied = tokio::task::spawn_blocking(move || engine::apply(&paths, &plan, &hooks)).await;
    state.forget_scan();
    state.touch();
    applied.ok()
}

/// `GET /api/backups`: newest first.
async fn backups(State(state): State<Arc<AppState>>) -> Response {
    let paths = state.paths.clone();
    let Ok(list) = tokio::task::spawn_blocking(move || engine::list_backups(&paths)).await else {
        return internal();
    };
    let home = acm_core::scan::util::Display::new(state.paths.home());
    let items: Vec<serde_json::Value> = list
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "createdAt": m.created_at,
                "kind": m.kind,
                "title": engine::backup_title(m),
                "status": m.status,
                "assetId": m.asset_id,
                "dir": home.path(&state.paths.backups_dir().join(&m.id)),
                "files": m.entries.iter().map(|e| home.path(&e.path)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Json(json!({ "backups": items })).into_response()
}

/// `POST /api/backups/{id}/restore-plan`: a plan that puts that backup back.
async fn restore_plan(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if !engine::is_backup_id(&id) {
        return backup_not_found();
    }
    let paths = state.paths.clone();
    let made = tokio::task::spawn_blocking(move || {
        engine::read_backup(&paths, &id).map(|_| engine::plan_restore(&paths, &id))
    })
    .await;
    let made = match made {
        Ok(Some(r)) => Ok(r),
        Ok(None) => return backup_not_found(),
        Err(e) => Err(e),
    };
    match made {
        Ok(Ok(plan)) => plan_response(&state, plan),
        Ok(Err(e)) => describe_error(&e),
        Err(_) => internal(),
    }
}

fn backup_not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        text::common::backup_not_found(),
    )
}

async fn api_not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        text!("存在しない API です", "There is no such API"),
    )
}

/// The language of an answer outside the API (a page without a session, a
/// plain-text error): the saved one, else the browser's first
/// (`Accept-Language`), else Japanese.
async fn page_lang(state: &AppState, headers: &HeaderMap) -> Lang {
    if let Some(l) = state.prefs.lock().await.prefs.lang {
        return l;
    }
    headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.trim().is_empty())
        .map(Lang::from_accept_language)
        .unwrap_or_default()
}

/// A plain-text answer in `lang`.
fn plain(status: StatusCode, lang: Lang, t: Text) -> Response {
    (status, t.pick(lang).to_owned()).into_response()
}

fn not_found_plain(lang: Lang) -> Response {
    plain(
        StatusCode::NOT_FOUND,
        lang,
        text!("見つかりません", "Not found"),
    )
}

fn html_page(status: StatusCode, lang: Lang, title: Text, message: Text) -> Response {
    let (l, title, message) = (lang.as_str(), title.pick(lang), message.pick(lang));
    let body = format!(
        "<!doctype html>\n<html lang=\"{l}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>acm</title></head>\
<body style=\"font-family: 'Yu Gothic UI', 'Segoe UI', sans-serif; margin: 2rem;\"><h1 style=\"font-size: 1.25rem;\">{title}</h1><p>{message}</p></body></html>\n"
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

fn launch_again_page(status: StatusCode, lang: Lang) -> Response {
    html_page(
        status,
        lang,
        text!("acm に接続できません", "Cannot connect to acm"),
        text!(
            "このページを開くには、acm.exe をもう一度起動してください。",
            "To open this page, launch acm.exe again."
        ),
    )
}

/// `index.html` with the saved preferences, so the first paint already
/// follows them:
///
/// - with a saved language, the first `<html lang="ja">` becomes
///   `<html lang="en" data-acm-lang="en">` (without that tag, the attribute
///   goes right after `<html`); without one, nothing changes (the screen
///   then follows the browser, not the OS);
/// - `<meta name="acm-prefs" content="{…}">` goes right after `<head>` (when
///   there is one) with the saved preferences only (never the unknown keys
///   of the file), escaped for an attribute. Its presence tells the screen
///   that the preferences came with the page.
///
/// Every value is one of a fixed set, so nothing else can reach the page.
fn inject_prefs(html: &str, saved: &Prefs) -> String {
    let mut out = html.to_owned();
    if let Some(lang) = saved.lang {
        let l = lang.as_str();
        const DEFAULT_TAG: &str = "<html lang=\"ja\">";
        if let Some(at) = out.find(DEFAULT_TAG) {
            out.replace_range(
                at..at + DEFAULT_TAG.len(),
                &format!("<html lang=\"{l}\" data-acm-lang=\"{l}\">"),
            );
        } else if let Some(at) = out.find("<html") {
            out.insert_str(at + "<html".len(), &format!(" data-acm-lang=\"{l}\""));
        }
    }
    if let Some(at) = out.find("<head>") {
        let json = serde_json::to_string(saved).unwrap_or_else(|_| "{}".into());
        let meta = format!(
            "<meta name=\"acm-prefs\" content=\"{}\">",
            attr_escape(&json)
        );
        out.insert_str(at + "<head>".len(), &meta);
    }
    out
}

/// `s` safe inside a double-quoted HTML attribute.
fn attr_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Value of the `code` query parameter (codes are hex, so no decoding is needed).
fn code_param(query: Option<&str>) -> Option<&str> {
    query?
        .split('&')
        .find_map(|kv| kv.strip_prefix("code="))
        .filter(|c| !c.is_empty())
}

/// Embedded file path for a request path, or `None` if it is not a safe name.
fn embedded_name(path: &str) -> Option<&str> {
    let rel = path.strip_prefix('/')?;
    if rel.is_empty()
        || rel.contains(['\\', '%', ':'])
        || rel
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return None;
    }
    Some(rel)
}

fn serve_embedded(name: &str, data: Vec<u8>, no_store: bool) -> Response {
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let mut content_type = mime.essence_str().to_string();
    if mime.type_() == mime_guess::mime::TEXT
        || mime.essence_str() == "application/javascript"
        || mime.essence_str() == "application/json"
    {
        content_type.push_str("; charset=utf-8");
    }
    let mut res = Response::new(Body::from(data));
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&content_type) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if no_store { "no-store" } else { "no-cache" }),
    );
    res
}

async fn static_handler(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return plain(
            StatusCode::METHOD_NOT_ALLOWED,
            page_lang(&state, req.headers()).await,
            text!("許可されていないメソッドです", "Method not allowed"),
        );
    }
    let path = req.uri().path();
    let is_index = path == "/" || path == "/index.html";

    if !is_index {
        let Some(name) = embedded_name(path) else {
            return not_found_plain(page_lang(&state, req.headers()).await);
        };
        if let Some(file) = Ui::get(name) {
            return serve_embedded(name, file.data.into_owned(), false);
        }
        // Missing files with an extension are real 404s; other paths are SPA routes.
        let last = name.rsplit('/').next().unwrap_or(name);
        if last.contains('.') {
            return not_found_plain(page_lang(&state, req.headers()).await);
        }
    }

    // Only GET redeems a code: a HEAD (link preview, prefetch) must not use it up.
    if req.method() == Method::GET
        && let Some(code) = code_param(req.uri().query())
    {
        let session = {
            let mut auth = state.auth();
            if auth.redeem_code(code) {
                Some(auth.create_session())
            } else {
                None
            }
        };
        return match session {
            Some(Ok(token)) => {
                state.touch();
                log::info!("起動コードを受け取り、セッションを開始しました");
                let cookie = format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/");
                (
                    StatusCode::SEE_OTHER,
                    [
                        (header::LOCATION, "/".to_string()),
                        (header::SET_COOKIE, cookie),
                        (header::CACHE_CONTROL, "no-store".to_string()),
                    ],
                )
                    .into_response()
            }
            Some(Err(e)) => {
                log::error!("{e}");
                html_page(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    page_lang(&state, req.headers()).await,
                    text!(
                        "セッションを開始できませんでした",
                        "Could not start a session"
                    ),
                    text!(
                        "acm.exe をもう一度起動してください。",
                        "Launch acm.exe again."
                    ),
                )
            }
            None if state.has_session(req.headers()) => {
                // A reloaded or reused launch URL in a browser that is already
                // signed in: just show the page.
                state.touch();
                (
                    StatusCode::SEE_OTHER,
                    [(header::LOCATION, "/"), (header::CACHE_CONTROL, "no-store")],
                )
                    .into_response()
            }
            None => {
                log::warn!("無効または使用済みの起動コードを受け取りました");
                launch_again_page(
                    StatusCode::FORBIDDEN,
                    page_lang(&state, req.headers()).await,
                )
            }
        };
    }

    if !state.has_session(req.headers()) {
        return launch_again_page(
            StatusCode::UNAUTHORIZED,
            page_lang(&state, req.headers()).await,
        );
    }
    state.touch();
    match Ui::get("index.html") {
        Some(file) => {
            let saved = state.prefs.lock().await.prefs;
            let data = match std::str::from_utf8(&file.data) {
                Ok(html) => inject_prefs(html, &saved).into_bytes(),
                Err(_) => file.data.into_owned(),
            };
            serve_embedded("index.html", data, true)
        }
        None => html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            page_lang(&state, req.headers()).await,
            text!("画面が見つかりません", "The screen was not found"),
            text!("acm を作り直してください。", "Build acm again."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acm_core::write::engine::WriteError;

    async fn body(res: Response) -> serde_json::Value {
        let b = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&b).unwrap()
    }

    /// The error body carries the parts of the problem apart; a part
    /// without a value is left out.
    #[tokio::test]
    async fn errors_are_sent_in_parts() {
        let dir = "~/.acm/backups/20261127-101500-1a2b3c";
        let res = describe_error(&WriteError::Cli {
            code: "cli_failed",
            reason: text!(
                "claude を実行しましたが、一覧での状態が求めた状態になっていません",
                "Ran claude, but the state in its list is not the requested one"
            ),
            output: Some("out".into()),
            dir: dir.into(),
        });
        assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
        let v = body(res).await;
        assert_eq!(v["error"], "cli_failed");
        assert!(
            v["message"]["ja"]
                .as_str()
                .unwrap()
                .ends_with("CLI の出力: out")
        );
        assert!(v["message"]["en"].is_string());
        assert_eq!(v["lines"].as_array().unwrap().len(), 1);
        assert_eq!(v["state"]["en"], "acm has not undone anything.");
        assert!(v["backup"]["ja"].as_str().unwrap().contains(dir));
        assert_eq!(v["backupDir"], dir);
        assert_eq!(v["cliOutput"], "out");
        assert!(v.get("left").is_none());

        let res = describe_error(&WriteError::RollbackFailed {
            cause: vec![text!(
                "~/a を置き換えできませんでした",
                "Could not replace ~/a"
            )],
            left: vec!["~/a".into()],
            dir: dir.into(),
        });
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let v = body(res).await;
        assert_eq!(v["left"], json!(["~/a"]));
        assert_eq!(v["lines"].as_array().unwrap().len(), 2);
        assert!(v.get("cliOutput").is_none());

        let res = describe_error(&PlanError::NotFound);
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let v = body(res).await;
        assert_eq!(v["lines"].as_array().unwrap().len(), 2);
        assert!(v.get("paths").is_none() && v.get("retryAt").is_none());

        // An update's files and the end of a rate limit go in fields of
        // their own (the screen lists the files and writes the time).
        let p = Problem {
            paths: vec!["scripts/run.py".into()],
            retry_at: Some("2026-11-29T10:00:00Z".into()),
            ..Problem::line(text!("更新しません", "acm does not update it"))
        };
        let v = body(problem_response(StatusCode::UNPROCESSABLE_ENTITY, "x", &p)).await;
        assert_eq!(v["paths"], json!(["scripts/run.py"]));
        assert_eq!(v["retryAt"], "2026-11-29T10:00:00Z");
        assert_eq!(v["lines"].as_array().unwrap().len(), 1);
        assert!(
            v["message"]["en"]
                .as_str()
                .unwrap()
                .contains("The files concerned: scripts/run.py.")
        );

        let v = body(bad_request()).await;
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 3, "{v}");
        assert_eq!(v["error"], "bad_request");
        assert_eq!(v["lines"][0]["ja"], "要求の形式が正しくありません。");
        assert_eq!(v["message"]["ja"], "要求の形式が正しくありません。");
        assert_eq!(v["message"]["en"], "The request is not valid.");
    }

    const INDEX: &str = "<!doctype html>\n<html lang=\"ja\">\n  <head>\n    <meta charset=\"utf-8\" />\n  </head>\n  <body></body>\n</html>\n";

    #[test]
    fn the_index_carries_the_saved_language_and_preferences() {
        let saved = prefs::parse(br#"{"lang":"en","kind":"mcp","zeta":"<b>"}"#).prefs;
        let html = inject_prefs(INDEX, &saved);
        assert!(
            html.contains("<html lang=\"en\" data-acm-lang=\"en\">"),
            "{html}"
        );
        assert!(
            html.contains(
                "<head><meta name=\"acm-prefs\" content=\"{&quot;lang&quot;:&quot;en&quot;,&quot;kind&quot;:&quot;mcp&quot;}\">"
            ),
            "{html}"
        );
        // The unknown keys of the file never reach the page.
        assert!(!html.contains("zeta"), "{html}");
        assert!(html.starts_with("<!doctype html>\n<html"));
    }

    #[test]
    fn without_a_saved_language_the_tag_stays() {
        let html = inject_prefs(INDEX, &Prefs::default());
        assert!(html.contains("<html lang=\"ja\">\n"), "{html}");
        assert!(!html.contains("data-acm-lang"), "{html}");
        assert!(html.contains("<meta name=\"acm-prefs\" content=\"{}\">"));
    }

    #[test]
    fn other_index_shapes_get_what_fits() {
        let en = prefs::parse(br#"{"lang":"en"}"#).prefs;
        // Another `<html>` tag: only the attribute is added.
        let html = inject_prefs("<html class=\"x\"><head></head></html>", &en);
        assert_eq!(
            html,
            "<html data-acm-lang=\"en\" class=\"x\"><head><meta name=\"acm-prefs\" content=\"{&quot;lang&quot;:&quot;en&quot;}\"></head></html>"
        );
        // No `<head>`: no meta.
        assert_eq!(inject_prefs("<p>x</p>", &en), "<p>x</p>");
    }

    #[test]
    fn attributes_are_escaped() {
        assert_eq!(
            attr_escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn code_param_parsing() {
        assert_eq!(code_param(Some("code=abc")), Some("abc"));
        assert_eq!(code_param(Some("x=1&code=abc")), Some("abc"));
        assert_eq!(code_param(Some("code=")), None);
        assert_eq!(code_param(None), None);
    }

    #[test]
    fn embedded_name_rejects_traversal() {
        assert_eq!(embedded_name("/assets/a.js"), Some("assets/a.js"));
        assert_eq!(embedded_name("/../x"), None);
        assert_eq!(embedded_name("/a/../x"), None);
        assert_eq!(embedded_name("/a%2f..%2fx"), None);
        assert_eq!(embedded_name("/a\\b"), None);
        assert_eq!(embedded_name("/C:/x"), None);
        assert_eq!(embedded_name("//x"), None);
    }

    #[test]
    fn session_cookie_parsing() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; acm_session=tok; b=2"),
        );
        assert_eq!(session_cookies(&h).collect::<Vec<_>>(), vec!["tok"]);
    }
}
