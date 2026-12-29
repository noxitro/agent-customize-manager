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
//! acm reaches the network only when the person asks, and never at start-up:
//!
//! - the Browse screen's listing, when it asks (`GET /api/market` on opening
//!   it and after a marketplace was applied, reusing copies younger than 24
//!   hours; `POST /api/market/refresh`) and a skill's detail
//!   (`GET /api/market/items/{id}`). `POST /api/market/plans` is not one of
//!   them (see below);
//! - the updates (P5): `POST /api/updates/check` (a check, one asset or all)
//!   and `POST /api/update-plans` (the plan of one update). acm itself asks
//!   GitHub only, for the lock-file skills ([`AppState::github`]); the git
//!   it starts for a working tree asks that tree's remote, outside acm's
//!   allow list (`ls-remote` for a check; for a plan also `fetch`, which
//!   writes the new commits' objects into the tree's `.git` and no ref).
//!   The plugins are compared with local copies (no network), and their
//!   plans read files only;
//! - the writes that start an official CLI (`claude`, `copilot` or
//!   `codex`): a plugin's switch (P4b, `plugin enable|disable`), its update
//!   (P5d, `plugin update`) and a marketplace's plan (stage M, `plugin
//!   marketplace add|remove`, and for Copilot its own list and the checks
//!   around a removal), the last two in `~/.acm/run`. The CLI may ask its
//!   own services, an update fetches the new version from the plugin's
//!   source and an addition clones the marketplace, all outside acm's allow
//!   list; the update's and the marketplace's plans name those hosts before
//!   the person approves them.
//!
//! Marketplaces (stage M): `POST /api/market/plans` makes the plan of an
//! addition, a removal or the question to Copilot from a fresh scan and the
//! files as they are — no network, no program started — and
//! `POST /api/plans/{id}/apply` applies it like any plan. acm does not
//! restore its backup (`not_restorable`). What Copilot answers about its own
//! list is held in memory for [`COPILOT_LIST_TTL`] and laid over its rows
//! (`GET /api/market`) and its plans; any application that ran Copilot's CLI
//! (a switch and an update too) lets it go.
//!
//! `GET /api/assets` only lays the stored results of the checks over the
//! list (`~/.acm/cache/updates.json`); it starts no program and asks no one.
//! That file is written under one lock ([`AppState::updates`]): by a check,
//! by an update plan (the end of a rate limit) and by the record of an
//! applied update.
//!
//! Writes (P4a) go through three steps, all inside the same guard:
//! `POST /api/plans` (or `POST /api/backups/{id}/restore-plan`) makes a plan
//! from the files as they are and returns its diff; `POST /api/plans/{id}/apply`
//! with the plan's digest applies it (one at a time, with a backup). The
//! server stops only after a write in progress has finished. An update of a
//! git working tree is a plan of one command (`git merge --ff-only`, its
//! undo `git reset --keep`) that holds no file; it is applied, kept and
//! counted among the plans of updates like the others. So is the update of
//! a plugin by its official CLI: the backup only keeps copies of the files
//! the CLI rewrites, for the record (acm does not restore it), and nothing
//! is undone when the CLI fails.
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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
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

use acm_core::market::manage::copilot::{self, ListAnswer};
use acm_core::market::manage::{self, MarketPlanRequest};
use acm_core::market::model::MarketResponse;
use acm_core::market::net::{HttpFetcher, Policy};
use acm_core::market::{self};
use acm_core::model::{AssetsResponse, MarketCode, UpdateCode};
use acm_core::paths::Paths;
use acm_core::safefs::ReadError;
use acm_core::scan::{self, util::is_asset_id};
use acm_core::text;
use acm_core::text::{Describe, Lang, Problem, Text};
use acm_core::update::{
    self, CheckCtx, CheckReport, CheckRequest, GithubBase, PlanRequest, UpdateError,
};
use acm_core::write::display::{self, PlanView};
use acm_core::write::engine::{self, Hooks, Plan, PlanKind};
use acm_core::write::subject::Subject;
use acm_core::write::toggle::{self, PlanError, Request as ToggleRequest};

use crate::app_update::{self, AppUpdate};
use crate::auth::{Auth, RandomError, ct_eq};
use crate::prefs::{self, Prefs, PrefsFile};

/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "acm_session";
/// Header carrying the relaunch secret on `/api/internal/launch-code`.
pub const RELAUNCH_HEADER: &str = "x-acm-relaunch-secret";
/// Path of the internal relaunch endpoint.
pub const LAUNCH_CODE_PATH: &str = "/api/internal/launch-code";
/// Path another acm process asks to bring the window to the front.
pub const SHOW_PATH: &str = "/api/internal/show";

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

/// How long what Copilot answered about its own marketplaces is used (stage
/// M).
pub const COPILOT_LIST_TTL: Duration = Duration::from_secs(10 * 60);

/// Plans kept waiting at most (the oldest go first).
pub const MAX_PLANS: usize = 32;

/// Plans that hold the files of an update (an update plan, or the restore
/// of an update's backup) kept waiting at most, among the [`MAX_PLANS`]
/// (the oldest go first).
pub const MAX_UPDATE_PLANS: usize = 2;

/// The bytes those plans hold at most, all together
/// ([`Plan::held_bytes`]): two update plans of the largest size
/// (`acm_core::update::lock::MAX_HELD_BYTES` each).
pub const MAX_UPDATE_HELD_BYTES: usize = 16 * 1024 * 1024;

/// The most assets one check may name.
const MAX_CHECK_IDS: usize = 5_000;

/// How long an applied update waits for its record in `updates.json`
/// before it answers (a check can hold that lock for minutes; the record
/// is then written after it, without the answer waiting).
const RECORD_WAIT: Duration = Duration::from_secs(2);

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
    /// Set when a marketplace's plan was applied: the listing in `market` is
    /// from before it and is not used again. A flag of its own, so the
    /// application never waits for a load in progress.
    market_old: AtomicBool,
    /// What Copilot last answered about its own marketplaces, and when
    /// ([`AppState::held_copilot_list`]).
    copilot_list: Mutex<Option<(Instant, ListAnswer)>>,
    /// How long that answer is used ([`COPILOT_LIST_TTL`]).
    copilot_list_ttl: Duration,
    /// Network client of the update checks and plans of the lock-file
    /// skills (built without connecting).
    update_fetcher: Option<HttpFetcher>,
    /// Where those ask GitHub: GitHub itself, or a local stand-in in tests.
    github: GithubBase,
    /// The one lock of `~/.acm/cache/updates.json`: held by a check, by
    /// the making of an update plan, and by the record of an applied
    /// update, so they run one at a time and none overwrites another. Not
    /// `write_lock`: the shutdown does not wait for a check (the programs
    /// it started end with acm, in their job).
    updates: tokio::sync::Mutex<()>,
    /// The stop signals of the checks that run or wait for their turn
    /// (`POST /api/updates/cancel` sets them all).
    checks: Mutex<Vec<Arc<AtomicBool>>>,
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
    /// The update of acm itself (the window looks for it).
    app_update: AppUpdate,
    /// Brings the window to the front (none with `--no-browser`).
    on_show: OnceLock<Box<dyn Fn() + Send + Sync>>,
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

    /// Asks the server to stop once no write is in progress.
    pub async fn shutdown_when_idle(&self) {
        let _writing = self.write_lock.lock().await;
        self.request_shutdown();
    }

    /// The update of acm itself.
    pub fn app_update(&self) -> &AppUpdate {
        &self.app_update
    }

    /// Sets what a second launch does to the window of this one.
    pub fn on_show(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_show.set(Box::new(f));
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

    /// The held answer of Copilot's own list (poisoning does not matter: one
    /// value, replaced whole).
    fn copilot_list(&self) -> MutexGuard<'_, Option<(Instant, ListAnswer)>> {
        self.copilot_list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What Copilot answered about its own marketplaces, while it is recent
    /// enough ([`COPILOT_LIST_TTL`]).
    fn held_copilot_list(&self) -> Option<ListAnswer> {
        let mut held = self.copilot_list();
        if held
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() >= self.copilot_list_ttl)
        {
            *held = None;
        }
        held.as_ref().map(|(_, answer)| answer.clone())
    }

    /// What applying `plan` leaves out of date, called before the write lock
    /// is let go. `ran` is `false` when it stopped before any command was
    /// started. A marketplace's plan makes the held listing old. A command of
    /// Copilot's CLI (a switch, an update or a marketplace's) lets the held
    /// list go, since the CLI may have changed what it listed; a list that
    /// was just asked for takes its place (an answer, or why there is none).
    fn after_apply(&self, plan: &Plan, ran: bool) {
        if matches!(plan.subject, Some(Subject::Market(_))) {
            self.market_old.store(true, Ordering::SeqCst);
        }
        let copilot_ran = ran && plan.commands.iter().any(|c| c.program == "copilot");
        if copilot_ran {
            let answer = copilot::take_answer(&self.paths);
            *self.copilot_list() = answer.map(|a| (Instant::now(), a));
        }
    }

    /// Keeps `plan` for its approval, the oldest going first past the
    /// limits ([`MAX_PLANS`], and [`MAX_UPDATE_PLANS`] and
    /// [`MAX_UPDATE_HELD_BYTES`] for the plans of updates). `None` when the
    /// plan alone holds more than all of them may.
    fn keep_plan(&self, plan: Plan) -> Option<Arc<Plan>> {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.retain(|_, (at, _)| at.elapsed() < self.plan_ttl);
        if !make_room(&mut plans, &plan) {
            return None;
        }
        let plan = Arc::new(plan);
        plans.insert(plan.id.clone(), (Instant::now(), plan.clone()));
        Some(plan)
    }

    /// Lets the oldest plans of updates go, so that fewer than
    /// [`MAX_UPDATE_PLANS`] are held: called by the plan being made right
    /// before it starts to hold its files (`before_holding` of
    /// [`update::plan_update`] and [`engine::plan_restore_holding`]), under
    /// the lock of the updates, which also covers keeping it
    /// ([`AppState::keep_plan`]). So no more than [`MAX_UPDATE_PLANS`] sets
    /// of files are in memory while one is made (the one being made among
    /// them), and a plan that is refused or fails before that point (already
    /// up to date, the rate limit, nothing to restore) drops none.
    fn room_for_an_update(&self) {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        while plans.values().filter(|(_, p)| holds_an_update(p)).count() >= MAX_UPDATE_PLANS {
            let Some(id) = oldest(&plans, true) else {
                break;
            };
            plans.remove(&id);
        }
    }

    /// The stop signals of the checks (poisoning does not matter: a list).
    fn checks(&self) -> MutexGuard<'_, Vec<Arc<AtomicBool>>> {
        self.checks.lock().unwrap_or_else(|e| e.into_inner())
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

/// Plans waiting for approval, by id, with the time each was made.
type Held = HashMap<String, (Instant, Arc<Plan>)>;

/// `true` for a plan that holds the files of an update: an update plan, or
/// the restore of an update's backup (or of a restore of one).
fn holds_an_update(plan: &Plan) -> bool {
    plan.kind == PlanKind::Update
        || matches!(
            &plan.subject,
            Some(Subject::Restore {
                update_base: Some(_),
                ..
            })
        )
}

/// The id of the oldest plan held (of the plans of updates only, or of all).
fn oldest(plans: &Held, only_updates: bool) -> Option<String> {
    plans
        .iter()
        .filter(|(_, (_, p))| !only_updates || holds_an_update(p))
        .min_by_key(|(_, (at, _))| *at)
        .map(|(id, _)| id.clone())
}

/// Makes room in `plans` for `new`, the oldest going first: fewer than
/// [`MAX_PLANS`] plans, and for a plan of an update, fewer than
/// [`MAX_UPDATE_PLANS`] of them holding at most [`MAX_UPDATE_HELD_BYTES`]
/// with it. `false` (nothing removed) when `new` alone holds more.
fn make_room(plans: &mut Held, new: &Plan) -> bool {
    if holds_an_update(new) {
        let size = new.held_bytes();
        if size > MAX_UPDATE_HELD_BYTES {
            return false;
        }
        loop {
            let (count, bytes) = plans
                .values()
                .filter(|(_, p)| holds_an_update(p))
                .fold((0usize, 0usize), |(n, b), (_, p)| {
                    (n + 1, b + p.held_bytes())
                });
            if count < MAX_UPDATE_PLANS && bytes + size <= MAX_UPDATE_HELD_BYTES {
                break;
            }
            let Some(id) = oldest(plans, true) else {
                break;
            };
            plans.remove(&id);
        }
    }
    while plans.len() >= MAX_PLANS {
        let Some(id) = oldest(plans, false) else {
            break;
        };
        plans.remove(&id);
    }
    true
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
/// is the home the asset scan reads. The updates ask GitHub itself, except
/// in a debug build that `main` pointed at a local stand-in
/// ([`use_test_github`]); the marketplace of such a build asks no one
/// outside this PC either.
pub async fn start(
    listener: TcpListener,
    relaunch_secret: String,
    idle_timeout: Duration,
    paths: Paths,
) -> std::io::Result<RunningServer> {
    #[allow(unused_mut)]
    let mut options = Options::default();
    #[allow(unused_mut)]
    let mut policy = Policy::production();
    #[cfg(debug_assertions)]
    match TEST_GITHUB.get().copied() {
        Some(Some(port)) => {
            log::warn!(
                "テスト用に、GitHub の代わりに 127.0.0.1:{port} へ問い合わせます(探索の掲載元には問い合わせません)"
            );
            options.github = Some(GithubBase::at(&format!("http://127.0.0.1:{port}")));
            options.github_policy = Some(Policy::loopback_for_tests(port));
            // The marketplace asks https addresses only, so this refuses all
            // of them before connecting: the e2e tests of the Browse screen
            // stay on this PC.
            policy = Policy::loopback_for_tests(port);
        }
        Some(None) => log::warn!(
            "{TEST_GITHUB_ENV} を無視しました(ACM_HOME を設定したときの http://127.0.0.1:<ポート> だけを使います)"
        ),
        None => {}
    }
    start_with_options(
        listener,
        relaunch_secret,
        idle_timeout,
        paths,
        policy,
        options,
    )
    .await
}

/// The variable that points a debug build at a local stand-in for GitHub
/// (`http://127.0.0.1:<port>`, the e2e tests). A release build has neither
/// this name nor anything that reads it.
#[cfg(debug_assertions)]
pub const TEST_GITHUB_ENV: &str = "ACM_TEST_GITHUB_BASE";

/// What [`use_test_github`] decided: the port of the stand-in, or `None`
/// when the variable was set but not accepted (the start logs it).
#[cfg(debug_assertions)]
static TEST_GITHUB: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();

/// Debug builds: points the updates of the lock-file skills (both GitHub's
/// API and its raw files) at the local stand-in `base` of
/// [`TEST_GITHUB_ENV`], when acm runs on a fake home (`acm_home`, the value
/// of `ACM_HOME`); `main` calls it with the environment before anything
/// starts, once. `true` when it was accepted. Only `http://127.0.0.1:<port>`
/// is: the network policy of the updates and of the marketplace is then
/// that port and nothing else (the marketplace's own addresses are https,
/// so it reads only what is on this PC and in acm's cache).
#[cfg(debug_assertions)]
pub fn use_test_github(
    acm_home: Option<std::ffi::OsString>,
    base: Option<std::ffi::OsString>,
) -> bool {
    let Some(base) = base.filter(|b| !b.is_empty()) else {
        return false;
    };
    let port = test_github_port(acm_home.as_deref(), &base);
    let _ = TEST_GITHUB.set(port);
    port.is_some()
}

/// The port of `base` when a fake home is set and `base` is
/// `http://127.0.0.1:<port>` (a `/` at the end allowed, nothing else).
#[cfg(debug_assertions)]
fn test_github_port(acm_home: Option<&std::ffi::OsStr>, base: &std::ffi::OsStr) -> Option<u16> {
    acm_home.filter(|h| !h.is_empty())?;
    let rest = base.to_str()?.strip_prefix("http://127.0.0.1:")?;
    let port = rest.strip_suffix('/').unwrap_or(rest);
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    port.parse::<u16>().ok().filter(|p| *p != 0)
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

/// Test seams of the write API, the preferences and the updates.
#[doc(hidden)]
pub struct Options {
    /// Write hooks (a disk that changes a file behind acm's back, ...).
    pub hooks: Hooks,
    pub plan_ttl: Duration,
    /// How long Copilot's own list is used ([`COPILOT_LIST_TTL`]).
    pub copilot_list_ttl: Duration,
    /// Runs (off the async thread) before each save of the preferences.
    pub before_prefs_save: Option<BeforePrefsSave>,
    /// Where the updates ask GitHub (a local stand-in); GitHub itself when
    /// `None`.
    pub github: Option<GithubBase>,
    /// The network policy of the updates; the marketplace's when `None`.
    pub github_policy: Option<Policy>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hooks: Hooks::default(),
            plan_ttl: PLAN_TTL,
            copilot_list_ttl: COPILOT_LIST_TTL,
            before_prefs_save: None,
            github: None,
            github_policy: None,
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
    let update_policy = options.github_policy.unwrap_or_else(|| policy.clone());
    let fetcher = HttpFetcher::new(policy)
        .inspect_err(|e| log::error!("マーケットの通信の準備に失敗しました: {e}"))
        .ok();
    let update_fetcher = HttpFetcher::new(update_policy)
        .inspect_err(|e| log::error!("更新の確認の通信の準備に失敗しました: {e}"))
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
        market_old: AtomicBool::new(false),
        copilot_list: Mutex::new(None),
        copilot_list_ttl: options.copilot_list_ttl,
        update_fetcher,
        github: options.github.unwrap_or_else(GithubBase::production),
        updates: tokio::sync::Mutex::new(()),
        checks: Mutex::new(Vec::new()),
        plans: Mutex::new(HashMap::new()),
        write_lock: tokio::sync::Mutex::new(()),
        hooks: Arc::new(options.hooks),
        plan_ttl: options.plan_ttl,
        relaunch_secret,
        auth: Mutex::new(Auth::default()),
        last_activity: Mutex::new(Instant::now()),
        shutdown_tx,
        app_update: AppUpdate::default(),
        on_show: OnceLock::new(),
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
        .route("/api/market/plans", post(create_market_plan))
        .route("/api/plans", post(create_plan))
        .route("/api/plans/{id}/apply", post(apply_plan))
        .route("/api/updates/check", post(check_updates))
        .route("/api/updates/cancel", post(cancel_checks))
        .route("/api/update-plans", post(create_update_plan))
        .route("/api/backups", get(backups))
        .route("/api/backups/{id}/restore-plan", post(restore_plan))
        .route("/api/prefs", get(get_prefs).patch(patch_prefs))
        .route("/api/shutdown", post(shutdown))
        .route("/api/app-update", get(get_app_update))
        .route("/api/app-update/check", post(app_update_check))
        .route("/api/app-update/install", post(app_update_install))
        .route(LAUNCH_CODE_PATH, post(launch_code))
        .route(SHOW_PATH, post(show_window))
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
/// (`state`, `left`, `backup` and `backupDir`, `cliOutput`, `paths`,
/// `retryAt`, `plugins` and `manual` only when they have a value).
/// Sentences are `{"ja": "…", "en": "…"}`.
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
    if !p.plugins.is_empty() {
        b["plugins"] = json!(p.plugins);
    }
    if let Some(m) = &p.manual {
        b["manual"] = json!(m);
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

    if path == LAUNCH_CODE_PATH || path == SHOW_PATH {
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
/// Loads are serialised, so a double click does not fetch twice. Copilot's
/// own list, when it was asked for recently, is laid over its rows (files
/// only).
async fn market_load(
    state: &Arc<AppState>,
    force: bool,
    held: &mut Option<Arc<MarketResponse>>,
) -> Result<Arc<MarketResponse>, Box<Response>> {
    let Some(fetcher) = &state.fetcher else {
        return Err(Box::new(no_network()));
    };
    // A marketplace applied from here on makes this listing old again.
    state.market_old.store(false, Ordering::SeqCst);
    let scan = state.scan().await.map_err(|e| {
        log::error!("資産の走査が異常終了しました: {e}");
        Box::new(scan_failed())
    })?;
    let started = Instant::now();
    let mut res = market::load(&state.paths, fetcher, &scan, SystemTime::now(), force).await;
    // Read after the load: a list let go meanwhile is not laid over.
    if let Some(answer) = state.held_copilot_list() {
        market::lay_copilot_list(&state.paths, &mut res, &answer, scan.cli.copilot);
    }
    let res = Arc::new(res);
    log::info!(
        "マーケットを読みました({} 件、{} ms{})",
        res.items.len(),
        started.elapsed().as_millis(),
        if force { "、手動の更新" } else { "" }
    );
    *held = Some(res.clone());
    Ok(res)
}

/// `GET /api/market`: every source's listings and status, and the
/// marketplaces of the plugin sources (`markets`, `add`, `cliList`). Copies
/// younger than 24 hours are reused without the network.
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
        // A listing from before a marketplace was added or removed is let go.
        if state.market_old.load(Ordering::SeqCst) {
            *held = None;
        }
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

/// `POST /api/market/plans` `{harness, action: "add" | "remove" | "list", …}`
/// ([`MarketPlanRequest`]): the plan of a marketplace's operation (a
/// `PlanView` of kind `market`), kept for its approval like any plan;
/// `POST /api/plans/{id}/apply` applies it. Made from a fresh scan, the files
/// as they are and the held list of Copilot: no network, no program started.
async fn create_market_plan(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<MarketPlanRequest>(&body) else {
        return bad_request();
    };
    let held = state.held_copilot_list().and_then(|a| a.result.ok());
    let paths = state.paths.clone();
    let made = tokio::task::spawn_blocking(move || {
        let scan = scan::scan(&paths);
        manage::plan(&paths, &scan, &req, held.as_deref())
    })
    .await;
    match made {
        Ok(Ok(plan)) => plan_response(&state, plan),
        Ok(Err(e)) => {
            log::info!("marketplace の計画を作りませんでした({}): {e}", e.code());
            describe_error(&e)
        }
        Err(_) => internal(),
    }
}

async fn shutdown(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    log::info!("画面からの終了要求を受け付けました");
    // A write in progress finishes first.
    state.shutdown_when_idle().await;
    Json(json!({ "ok": true }))
}

/// Brings the window to the front for a second launch (`shown: false` when
/// this acm has no window).
async fn show_window(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let shown = match state.on_show.get() {
        Some(f) => {
            f();
            true
        }
        None => false,
    };
    Json(json!({ "shown": shown }))
}

/// `GET /api/app-update`: the version that runs and where its update stands.
/// `supported: false` without a window, which is what looks for updates.
async fn get_app_update(State(state): State<Arc<AppState>>) -> Response {
    app_update_answer(&state)
}

fn app_update_answer(state: &AppState) -> Response {
    let mut body = serde_json::to_value(state.app_update.stage()).unwrap_or_else(|_| json!({}));
    body["current"] = json!(VERSION);
    body["supported"] = json!(state.app_update.supported());
    Json(body).into_response()
}

/// `POST /api/app-update/check`: starts a check and answers at once.
async fn app_update_check(State(state): State<Arc<AppState>>) -> Response {
    state.app_update.ask(app_update::Request::Check);
    app_update_answer(&state)
}

/// `POST /api/app-update/install`: closes acm, installs the downloaded version
/// and starts it. Does nothing when no version is ready.
async fn app_update_install(State(state): State<Arc<AppState>>) -> Response {
    state.app_update.ask(app_update::Request::Install);
    app_update_answer(&state)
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
    if let Some(c) = UpdateCode::parse(code) {
        return update_status(c);
    }
    if let Some(c) = MarketCode::parse(code) {
        return market_status(c);
    }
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

/// The status of the codes of the updates (every one, with no wildcard:
/// a new code must be placed here). A failure of the network is
/// `fetch_failed` (a check stores the same code).
fn update_status(c: UpdateCode) -> StatusCode {
    match c {
        UpdateCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        UpdateCode::FetchFailed => StatusCode::BAD_GATEWAY,
        // A new plan gets through (like `stale`).
        UpdateCode::UpstreamChanged | UpdateCode::RemoteMoved => StatusCode::CONFLICT,
        UpdateCode::NotUpdatable
        | UpdateCode::NotRestorable
        | UpdateCode::TooLarge
        | UpdateCode::FolderMissing
        | UpdateCode::GitDirty
        | UpdateCode::GitDetached
        | UpdateCode::GitNoUpstream
        | UpdateCode::GitLocalUpstream
        | UpdateCode::GitUpstreamGone
        | UpdateCode::GitDiverged
        | UpdateCode::GitAhead
        | UpdateCode::GitAuth
        | UpdateCode::GitTimeout
        | UpdateCode::GitUnsafeDir
        | UpdateCode::GitLocked
        | UpdateCode::GitMissing
        | UpdateCode::GitTooOld
        | UpdateCode::GitFailed
        | UpdateCode::GitLfs
        | UpdateCode::GitGitlink
        | UpdateCode::GitSymlink
        | UpdateCode::GitFilter
        | UpdateCode::GitShallow
        | UpdateCode::CliRefusedCommand => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// The status of the codes of the marketplaces (every one, with no
/// wildcard, as [`update_status`]). Their other codes are the writes' and
/// the updates' (`stale`, `not_restorable`, `cli_failed`, ...).
fn market_status(c: MarketCode) -> StatusCode {
    match c {
        // A new plan gets through once the list is read again.
        MarketCode::NotFound => StatusCode::NOT_FOUND,
        // Copilot's CLI answered with a refusal, like `cli_failed`.
        MarketCode::HasPlugins => StatusCode::BAD_GATEWAY,
        MarketCode::SourceInvalid
        | MarketCode::RefInvalid
        | MarketCode::NameInvalid
        | MarketCode::Reserved
        | MarketCode::Exists
        | MarketCode::NotRemovable => StatusCode::UNPROCESSABLE_ENTITY,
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

/// A plan that holds more than the plans of updates may, all together.
fn plan_too_large() -> Response {
    json_error(
        StatusCode::UNPROCESSABLE_ENTITY,
        UpdateCode::TooLarge.as_str(),
        text!(
            "変わるファイルが大きすぎるため、acm ではこの計画を作れません(合わせて {mib} MiB まで)",
            "acm cannot make this plan because the files it changes are too large (up to {mib} MiB in all)",
            mib = MAX_UPDATE_HELD_BYTES / (1024 * 1024),
        ),
    )
}

fn plan_response(state: &AppState, plan: Plan) -> Response {
    let (title, size) = (plan.title.ja().to_owned(), plan.held_bytes());
    let Some(plan) = state.keep_plan(plan) else {
        log::warn!("計画が大きすぎるため保持しませんでした({size} バイト): {title}");
        return plan_too_large();
    };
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
    match tokio::spawn(apply_locked(state.clone(), plan))
        .await
        .ok()
        .flatten()
    {
        Some(Ok(done)) => {
            let mut v = json!({
                "ok": true,
                "backupId": done.backup_id,
                "backupDir": acm_core::scan::util::Display::new(state.paths.home()).path(&done.backup_dir),
            });
            // An update: what its check noticed, and how it ended.
            if !done.notes.is_empty() {
                v["notes"] = json!(done.notes);
            }
            if let Some(o) = &done.outcome {
                v["outcome"] = json!(o);
            }
            Json(v).into_response()
        }
        Some(Err(e)) => describe_error(&e),
        None => internal(),
    }
}

/// Applies `plan` under the write lock (off the async thread), then marks
/// the scan as old and the server as active. Runs as a task of its own
/// ([`apply_plan`]), so the lock, the write and what follows it are one
/// step that a client hanging up does not cut short: the next write and
/// the shutdown wait for the end of this one. Nothing stops it on the way
/// (`POST /api/updates/cancel` stops checks only): an update or a
/// marketplace's plan by an official CLI holds the lock until the CLI ends
/// or reaches its own time limit. Before the lock is let go, what the write
/// made old is let go too ([`AppState::after_apply`]; Copilot's answer to a
/// list is taken and held there). An applied update is then recorded in
/// `updates.json` ([`record_update`]), after the write lock is let go.
/// `None` when the write stopped (a panic).
async fn apply_locked(
    state: Arc<AppState>,
    plan: Arc<Plan>,
) -> Option<Result<engine::Applied, engine::WriteError>> {
    let applied = {
        let _writing = state.write_lock.lock().await;
        let paths = state.paths.clone();
        let hooks = state.hooks.clone();
        let p = plan.clone();
        let applied = tokio::task::spawn_blocking(move || engine::apply(&paths, &p, &hooks)).await;
        state.forget_scan();
        // These three are of before any command; everything else (a panic
        // included) may have started one.
        let ran = !matches!(
            applied,
            Ok(Err(engine::WriteError::Stale(_)
                | engine::WriteError::StaleLaunch(_)
                | engine::WriteError::CliStart { .. }))
        );
        state.after_apply(&plan, ran);
        state.touch();
        applied.ok()
    };
    if let Some(Ok(done)) = &applied
        && matches!(plan.subject, Some(Subject::Update(_)))
    {
        // A task of its own: when a check holds the lock of `updates.json`,
        // the answer goes first and the record follows the check.
        let record = tokio::spawn(record_update(state.clone(), plan, done.clone()));
        if tokio::time::timeout(RECORD_WAIT, record).await.is_err() {
            log::info!("更新の確認が終わってから、適用した更新を記録します");
        }
    }
    applied
}

/// Records an applied update in `updates.json` (the asset is up to date
/// now), under the lock of that file.
async fn record_update(state: Arc<AppState>, plan: Arc<Plan>, done: engine::Applied) {
    let _updates = state.updates.lock().await;
    let paths = state.paths.clone();
    let recorded = tokio::task::spawn_blocking(move || {
        update::state::record_applied(&paths, &plan, &done);
    })
    .await;
    if recorded.is_err() {
        log::error!("適用した更新の記録が異常終了しました");
    }
    state.forget_scan();
}

/// `GET /api/backups`: newest first. `files` are what a restore puts back;
/// `kept` the files copied for the record only (an update by an official
/// CLI: the files it rewrites, which acm does not restore).
async fn backups(State(state): State<Arc<AppState>>) -> Response {
    let paths = state.paths.clone();
    let Ok(list) = tokio::task::spawn_blocking(move || engine::list_backups(&paths)).await else {
        return internal();
    };
    let home = acm_core::scan::util::Display::new(state.paths.home());
    let items: Vec<serde_json::Value> = list
        .iter()
        .map(|m| {
            // An update is `toggle` in its manifest; its subject says what
            // it is. One by an official CLI cannot be restored by acm.
            let restorable = update::restore::restorable(m);
            let mut v = json!({
                "id": m.id,
                "createdAt": m.created_at,
                "kind": engine::backup_kind(m),
                "restorable": restorable.is_ok(),
                "title": engine::backup_title(m),
                "status": m.status,
                "assetId": m.asset_id,
                "dir": home.path(&state.paths.backups_dir().join(&m.id)),
                "files": m.entries.iter().map(|e| home.path(&e.path)).collect::<Vec<_>>(),
            });
            if let Err(why) = restorable {
                v["reason"] = json!(why);
            }
            // The copies a CLI update keeps (none when the file was absent).
            let kept: Vec<String> = m
                .kept
                .iter()
                .filter(|k| k.blob.is_some())
                .map(|k| home.path(&k.path))
                .collect();
            if !kept.is_empty() {
                v["kept"] = json!(kept);
            }
            // A git update copies no file: where it moved `HEAD` instead.
            if let Some(g) = update::restore::git_moved(m) {
                v["git"] = json!({
                    "toplevel": acm_core::scan::util::mask_user_dirs(&home.path(g.toplevel)),
                    "branch": g.branch,
                    "from": update::git::short(g.from),
                    "to": update::git::short(g.to),
                    // How restoring it moves `HEAD` (the list says when
                    // acm cannot).
                    "restoreBy": if g.restore_forward { "merge" } else { "reset" },
                });
            }
            v
        })
        .collect();
    Json(json!({ "backups": items })).into_response()
}

/// `POST /api/backups/{id}/restore-plan`: a plan that puts that backup back.
/// The restore of an update holds its files like an update plan: it is
/// made and kept under the lock of the updates, and room is made for it
/// right before it holds them ([`AppState::room_for_an_update`]). That of a
/// git update is one git command (the undo, `reset --keep`, or the update
/// again), made after git read the working tree; it holds no file and is
/// counted among the plans of updates when it is kept.
async fn restore_plan(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if !engine::is_backup_id(&id) {
        return backup_not_found();
    }
    let paths = state.paths.clone();
    let read_id = id.clone();
    let Ok(m) = tokio::task::spawn_blocking(move || engine::read_backup(&paths, &read_id)).await
    else {
        return internal();
    };
    let Some(m) = m else {
        return backup_not_found();
    };
    let holds = update::restore::update_subject(&m).is_some();
    // A task of its own: the lock stays held until the plan is kept, even
    // when the client hangs up.
    let made = tokio::spawn(async move {
        let _updates = if holds {
            Some(state.updates.lock().await)
        } else {
            None
        };
        let st = state.clone();
        let made = tokio::task::spawn_blocking(move || {
            let room = || {
                if holds {
                    st.room_for_an_update();
                }
            };
            engine::plan_restore_holding(&st.paths, &id, &room)
        })
        .await;
        match made {
            Ok(Ok(plan)) => plan_response(&state, plan),
            Ok(Err(e)) => describe_error(&e),
            Err(_) => internal(),
        }
    })
    .await;
    made.unwrap_or_else(|_| internal())
}

fn backup_not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        text::common::backup_not_found(),
    )
}

// ---- updates (P5) -----------------------------------------------------------

/// `POST /api/updates/check` `{assetIds?}`: checks the assets acm can check
/// (all of them, or those named; an item of a plugin stands for its
/// plugin) and stores what it found in `updates.json`. Answers with the
/// counts (`UpdateCheckResponse`); the screen reads the list again for the
/// states. It may ask the network (see the module docs) and runs one at a
/// time with the update plans. A client that hangs up does not stop it
/// ([`run_check`]); `POST /api/updates/cancel` does, between two reads.
async fn check_updates(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let req = if body.iter().all(u8::is_ascii_whitespace) {
        CheckRequest::default()
    } else {
        match serde_json::from_slice::<CheckRequest>(&body) {
            Ok(r) => r,
            Err(_) => return bad_request(),
        }
    };
    if let Some(ids) = &req.asset_ids
        && (ids.len() > MAX_CHECK_IDS || !ids.iter().all(|i| is_asset_id(i)))
    {
        return bad_request();
    }
    let cancel = Arc::new(AtomicBool::new(false));
    state.checks().push(cancel.clone());
    match tokio::spawn(run_check(state.clone(), req, cancel))
        .await
        .ok()
        .flatten()
    {
        Some(report) => Json(report).into_response(),
        None => internal(),
    }
}

/// Runs one check under the lock of the updates, as a task of its own
/// ([`check_updates`]): a fresh scan, then [`update::check_all`] off the
/// async thread (git runs there; the network is driven by the runtime).
/// `None` when the check stopped (a panic).
async fn run_check(
    state: Arc<AppState>,
    req: CheckRequest,
    cancel: Arc<AtomicBool>,
) -> Option<CheckReport> {
    let report = {
        let _updates = state.updates.lock().await;
        let st = state.clone();
        let flag = cancel.clone();
        let rt = tokio::runtime::Handle::current();
        let checked = tokio::task::spawn_blocking(move || {
            let scan = scan::scan(&st.paths);
            let ctx = CheckCtx {
                paths: &st.paths,
                github: &st.github,
                now: SystemTime::now(),
                cancel: &flag,
            };
            rt.block_on(update::check_all(
                &ctx,
                st.update_fetcher.as_ref(),
                &scan,
                &req,
            ))
        })
        .await;
        state.forget_scan();
        state.touch();
        checked.ok()
    };
    state.checks().retain(|c| !Arc::ptr_eq(c, &cancel));
    match &report {
        Some(r) if r.cancelled => log::info!("更新の確認を途中で止めました"),
        Some(_) => {}
        None => log::error!("更新の確認が異常終了しました"),
    }
    report
}

/// `POST /api/updates/cancel`: stops the checks that run (what is left is
/// not asked; what they found so far is kept) or wait for their turn.
/// `running` says whether there was one.
async fn cancel_checks(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let running = {
        let checks = state.checks();
        for c in checks.iter() {
            c.store(true, Ordering::Relaxed);
        }
        !checks.is_empty()
    };
    if running {
        log::info!("更新の確認を止めます");
    }
    Json(json!({ "ok": true, "running": running }))
}

/// `POST /api/update-plans` `{assetId}`: the plan of one update, made from a
/// fresh scan (a `PlanView` of kind `update`) and kept for its approval
/// like any plan; `POST /api/plans/{id}/apply` applies it. The oldest plan
/// of an update goes when [`MAX_UPDATE_PLANS`] are held, right before the
/// new one starts to hold its files (they would be a third set in memory),
/// so a plan that is refused or fails before drops none (a git plan holds
/// no file: the oldest goes when it is kept, [`make_room`]). Making it may
/// ask the network (the new version's files; git: the remote's new
/// commits), one at a time with the checks; nothing else is written but
/// the objects git fetches (no ref, no file of the working tree).
async fn create_update_plan(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<PlanRequest>(&body) else {
        return bad_request();
    };
    if !is_asset_id(&req.asset_id) {
        return describe_error(&UpdateError::NotFound);
    }
    tokio::spawn(make_update_plan(state.clone(), req))
        .await
        .unwrap_or_else(|_| internal())
}

/// Makes the plan and keeps it under the lock of the updates, as a task of
/// its own (the lock stays held until the plan is kept, even when the
/// client hangs up): one plan of an update is made at a time, and room for
/// it is made under the same lock ([`AppState::room_for_an_update`]).
async fn make_update_plan(state: Arc<AppState>, req: PlanRequest) -> Response {
    let _updates = state.updates.lock().await;
    let st = state.clone();
    let rt = tokio::runtime::Handle::current();
    let made = tokio::task::spawn_blocking(move || {
        let scan = scan::scan(&st.paths);
        let never = AtomicBool::new(false);
        let ctx = CheckCtx {
            paths: &st.paths,
            github: &st.github,
            now: SystemTime::now(),
            cancel: &never,
        };
        let room = || st.room_for_an_update();
        rt.block_on(update::plan_update(
            &ctx,
            st.update_fetcher.as_ref(),
            &scan,
            &req,
            &room,
        ))
    })
    .await;
    state.touch();
    match made {
        Ok(Ok(plan)) => plan_response(&state, plan),
        Ok(Err(e)) => {
            log::info!("更新の計画を作りませんでした({}): {e}", e.code());
            describe_error(&e)
        }
        Err(_) => internal(),
    }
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
    use acm_core::write::engine::{PluginsRefusal, WriteError};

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

    /// Every code of the marketplaces has its status, and Copilot's refusal
    /// carries the plugins and the command apart.
    #[tokio::test]
    async fn the_codes_of_marketplaces_have_their_statuses() {
        for c in MarketCode::ALL {
            let want = match c {
                MarketCode::NotFound => 404,
                MarketCode::HasPlugins => 502,
                _ => 422,
            };
            assert_eq!(write_status(c.as_str()).as_u16(), want, "{}", c.as_str());
        }
        assert_eq!(write_status("not_restorable").as_u16(), 422);
        for code in ["cli_not_found", "cli_unsupported", "parse", "unsupported"] {
            assert_eq!(write_status(code).as_u16(), 422, "{code}");
        }

        let res = describe_error(&WriteError::HasPlugins {
            reason: text!("外しませんでした", "It was not removed"),
            refused: Box::new(PluginsRefusal {
                plugins: vec!["alpha".into()],
                manual: "copilot plugin marketplace remove --force tools".into(),
            }),
            output: Some("out".into()),
            dir: "~/.acm/backups/x".into(),
        });
        assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
        let v = body(res).await;
        assert_eq!(v["error"], "market_has_plugins");
        assert_eq!(v["plugins"], json!(["alpha"]));
        assert_eq!(
            v["manual"],
            "copilot plugin marketplace remove --force tools"
        );
        assert_eq!(v["cliOutput"], "out");
        assert_eq!(v["state"]["en"], "acm has not undone anything.");
        let v = body(bad_request()).await;
        assert!(v.get("plugins").is_none() && v.get("manual").is_none());
    }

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

    /// Every code of the updates has its status (none is a 500), and the
    /// ones the screen tells apart have theirs.
    #[test]
    fn every_update_code_has_a_status() {
        for c in UpdateCode::ALL {
            let s = write_status(c.as_str());
            assert_ne!(s, StatusCode::INTERNAL_SERVER_ERROR, "{}", c.as_str());
            assert!(s.is_client_error() || s.is_server_error(), "{}", c.as_str());
        }
        for (code, status) in [
            ("rate_limited", StatusCode::TOO_MANY_REQUESTS),
            ("fetch_failed", StatusCode::BAD_GATEWAY),
            ("not_updatable", StatusCode::UNPROCESSABLE_ENTITY),
            ("not_restorable", StatusCode::UNPROCESSABLE_ENTITY),
            ("cli_refused_command", StatusCode::UNPROCESSABLE_ENTITY),
            ("git_dirty", StatusCode::UNPROCESSABLE_ENTITY),
            ("git_shallow", StatusCode::UNPROCESSABLE_ENTITY),
            ("too_large", StatusCode::UNPROCESSABLE_ENTITY),
            ("upstream_changed", StatusCode::CONFLICT),
            ("remote_moved", StatusCode::CONFLICT),
            // The codes of the writes are as before.
            ("stale", StatusCode::CONFLICT),
            ("not_found", StatusCode::NOT_FOUND),
            ("cli_failed", StatusCode::BAD_GATEWAY),
            ("io", StatusCode::INTERNAL_SERVER_ERROR),
        ] {
            assert_eq!(write_status(code), status, "{code}");
        }
        // One name for a failed network: the check's old `network` is not
        // a code of the wire any more.
        assert_eq!(UpdateCode::parse("network"), None);
    }

    /// The codes a git update can answer with, from its plan, its
    /// application (the fast-forward) and the plan and application of its
    /// undo (`reset --keep`): the refusals are 422, what a new plan gets
    /// through is 409 (like `stale`), git's failures are 502 (like the
    /// official CLIs'). `verify_failed` and `backup_failed` stay what they
    /// are for every write (one code each).
    #[test]
    fn the_codes_of_git_updates_have_their_statuses() {
        let refusals = [
            // The plan (and the check's codes it shares).
            "not_updatable",
            "git_dirty",
            "git_detached",
            "git_no_upstream",
            "git_local_upstream",
            "git_upstream_gone",
            "git_diverged",
            "git_ahead",
            "git_auth",
            "git_timeout",
            "git_unsafe_dir",
            "git_locked",
            "git_missing",
            "git_too_old",
            "git_failed",
            "git_lfs",
            "git_gitlink",
            "git_symlink",
            "git_filter",
            "git_shallow",
            "too_large",
            // The application: git cannot be started as planned.
            "cli_not_found",
            "cli_unsupported",
            // The undo: its record, the working tree gone, nothing to do.
            "not_restorable",
            "unsupported",
        ];
        for code in refusals {
            assert_eq!(
                write_status(code),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{code}"
            );
        }
        for code in ["remote_moved", "stale", "digest_mismatch"] {
            assert_eq!(write_status(code), StatusCode::CONFLICT, "{code}");
        }
        assert_eq!(write_status("plan_not_found"), StatusCode::NOT_FOUND);
        for code in ["fetch_failed", "cli_failed", "cli_timeout"] {
            assert_eq!(write_status(code), StatusCode::BAD_GATEWAY, "{code}");
        }
        for code in ["verify_failed", "backup_failed"] {
            assert_eq!(
                write_status(code),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{code}"
            );
        }
        // The codes a new plan gets through are those the core calls so.
        for c in UpdateCode::ALL {
            assert_eq!(
                write_status(c.as_str()) == StatusCode::CONFLICT,
                c.retryable(),
                "{}",
                c.as_str()
            );
        }
    }

    /// The codes an update by an official CLI (P5d) can answer with, from
    /// its plan, the checks right before the CLI starts, the CLI's run and
    /// the check of what it left, and the restore of its backup: the
    /// refusals are 422 (an approval the CLI asks for among them), a record
    /// or a program that changed after the plan is 409 (a new plan gets
    /// through), what the CLI did or answered is 502.
    #[test]
    fn the_codes_of_plugin_updates_have_their_statuses() {
        for code in [
            // The plan, `~/.acm/run` unusable, the CLI writes elsewhere.
            "not_updatable",
            // The CLI cannot be started as planned, a command acm does not
            // make, settings that do not parse.
            "cli_not_found",
            "cli_unsupported",
            "unsupported",
            "parse",
            // The CLI asks to approve a command the marketplace declares.
            "cli_refused_command",
            // Its backup.
            "not_restorable",
        ] {
            assert_eq!(
                write_status(code),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{code}"
            );
        }
        // The installed record changed, or another program answers to the
        // CLI's name (`StaleLaunch`).
        assert_eq!(write_status("stale"), StatusCode::CONFLICT);
        for code in ["cli_failed", "cli_unexpected", "cli_timeout"] {
            assert_eq!(write_status(code), StatusCode::BAD_GATEWAY, "{code}");
        }
        assert_eq!(
            UpdateCode::parse("cli_refused_command"),
            Some(UpdateCode::CliRefusedCommand)
        );
        assert!(!UpdateCode::CliRefusedCommand.retryable());
        assert_eq!(
            WriteError::StaleLaunch("claude".into()).code(),
            "stale",
            "a program that changed is stale"
        );
    }

    /// The refusal of a plan too large to keep, in both languages.
    #[tokio::test]
    async fn a_plan_too_large_is_refused_in_both_languages() {
        let res = plan_too_large();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let v = body(res).await;
        assert_eq!(v["error"], "too_large");
        assert_eq!(
            v["message"]["en"],
            "acm cannot make this plan because the files it changes are too large (up to 16 MiB in all)."
        );
        assert_eq!(
            v["message"]["ja"],
            "変わるファイルが大きすぎるため、acm ではこの計画を作れません(合わせて 16 MiB まで)。"
        );
        assert!(!acm_core::text::has_japanese(
            v["message"]["en"].as_str().unwrap()
        ));
    }

    /// A plan of `kind` holding `bytes` (old and new states together).
    fn plan_of(kind: PlanKind, bytes: usize) -> Plan {
        use acm_core::write::engine::{Change, Format, Role, Snap};
        let changes = if bytes == 0 {
            Vec::new()
        } else {
            vec![Change {
                path: std::path::PathBuf::from("x"),
                before: Snap::File(vec![0; bytes / 2]),
                after: Snap::File(vec![1; bytes - bytes / 2]),
                format: Format::Raw,
                role: Role::File,
                summary: None,
                warning: None,
            }]
        };
        Plan::new(
            kind,
            text!("計画", "Plan"),
            None,
            None,
            changes,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    fn hold(plans: &mut Held, p: Plan) -> String {
        assert!(make_room(plans, &p));
        let id = p.id.clone();
        plans.insert(id.clone(), (Instant::now(), Arc::new(p)));
        // Distinct times: the oldest is the first one held.
        std::thread::sleep(Duration::from_millis(2));
        id
    }

    /// At most two plans of updates (the restores of updates among them),
    /// 16 MiB all together; the oldest goes first, the other plans stay.
    #[test]
    fn the_plans_of_updates_are_capped() {
        const MIB: usize = 1024 * 1024;
        let mut plans = Held::new();
        let toggle = hold(&mut plans, plan_of(PlanKind::Toggle, 4 * MIB));
        let a = hold(&mut plans, plan_of(PlanKind::Update, 8 * MIB));
        let b = hold(&mut plans, plan_of(PlanKind::Update, 8 * MIB));
        assert_eq!(plans.len(), 3);
        // A third: the oldest update goes, the switch stays.
        let c = hold(&mut plans, plan_of(PlanKind::Update, MIB));
        assert!(!plans.contains_key(&a) && plans.contains_key(&b) && plans.contains_key(&c));
        assert!(plans.contains_key(&toggle));
        // The restore of an update counts as one.
        let subject = Subject::Restore {
            of_id: None,
            base: None,
            depth: 1,
            legacy_title: None,
            update_base: Some(acm_core::write::subject::UpdateSubject {
                asset_name: "pdf".into(),
                method: acm_core::model::UpdateMethod::SkillLock,
                from: "1111111".into(),
                to: "2222222".into(),
                origin: "o/r".into(),
                lock: None,
                git: None,
                created_dirs: Vec::new(),
                dir_roots: Vec::new(),
                assets: Vec::new(),
            }),
        };
        let restore = plan_of(PlanKind::Restore, 2 * MIB).with_subject(subject);
        assert!(holds_an_update(&restore));
        let r = hold(&mut plans, restore);
        assert!(!plans.contains_key(&b) && plans.contains_key(&c) && plans.contains_key(&r));
        // Bytes: for 14 MiB the oldest goes (two are held) and 2 + 14 MiB
        // fit; 15 MiB more does not fit next to 14 MiB, so both go.
        let d = hold(&mut plans, plan_of(PlanKind::Update, 14 * MIB));
        assert!(!plans.contains_key(&c) && plans.contains_key(&r) && plans.contains_key(&d));
        let e = hold(&mut plans, plan_of(PlanKind::Update, 15 * MIB));
        assert!(!plans.contains_key(&r) && !plans.contains_key(&d) && plans.contains_key(&e));
        let held: usize = plans
            .values()
            .filter(|(_, p)| holds_an_update(p))
            .map(|(_, p)| p.held_bytes())
            .sum();
        assert!(held <= MAX_UPDATE_HELD_BYTES, "{held}");
        // A plan larger than all of them may hold is not kept, and
        // nothing goes for it.
        let before: Vec<String> = plans.keys().cloned().collect();
        assert!(!make_room(
            &mut plans,
            &plan_of(PlanKind::Update, MAX_UPDATE_HELD_BYTES + 2)
        ));
        let mut after: Vec<String> = plans.keys().cloned().collect();
        let mut before = before;
        before.sort();
        after.sort();
        assert_eq!(before, after);
        // A plain restore is not an update's.
        assert!(!holds_an_update(&plan_of(PlanKind::Restore, MIB)));
    }

    /// The stand-in for GitHub: a fake home and `http://127.0.0.1:<port>`
    /// only.
    #[cfg(debug_assertions)]
    #[test]
    fn the_test_github_needs_a_fake_home_and_a_local_port() {
        use std::ffi::OsStr;
        let home = Some(OsStr::new("C:/tmp/home"));
        let port = |h: Option<&OsStr>, b: &str| test_github_port(h, OsStr::new(b));
        assert_eq!(port(home, "http://127.0.0.1:5123"), Some(5123));
        assert_eq!(port(home, "http://127.0.0.1:5123/"), Some(5123));
        // Without a fake home (the real one): never.
        assert_eq!(port(None, "http://127.0.0.1:5123"), None);
        assert_eq!(port(Some(OsStr::new("")), "http://127.0.0.1:5123"), None);
        for bad in [
            "https://127.0.0.1:5123",
            "http://localhost:5123",
            "http://127.0.0.2:5123",
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:0",
            "http://127.0.0.1:70000",
            "http://127.0.0.1:5123/x",
            "http://127.0.0.1:5123//",
            "http://127.0.0.1:+5",
            "https://api.github.com",
            "",
        ] {
            assert_eq!(port(home, bad), None, "{bad}");
        }
        // Not set: nothing is decided (the start keeps GitHub itself).
        assert!(!use_test_github(Some("h".into()), None));
        assert!(!use_test_github(Some("h".into()), Some("".into())));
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
