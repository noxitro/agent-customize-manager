//! `~/.acm/cache/updates.json`: what the update checks found (P5), kept
//! between runs so the list shows it without the network. It holds codes,
//! versions and hashes only, never a sentence (the sentences are made from
//! the codes each time, in both languages).
//!
//! ```json
//! {"version":1,
//!  "github":{"rateLimitedUntil":null},
//!  "lock":{"owner/repo@HEAD":{"checkedAt":"…","top":"<sha>","truncated":false,"folders":{"skills/x":"<tree sha>"},"error":null}},
//!  "git":{"<normalised toplevel>":{"checkedAt":"…","head":"<sha>","branch":"main","remote":"origin","host":"github.com",
//!          "remoteSha":"<sha>","relation":"behind","behind":3,"error":null}},
//!  "plugins":{"<asset id>":{"checkedAt":"…","installed":"1.0.0","latest":"1.1.0","basis":"localCopy","copyDate":"…","error":null}}}
//! ```
//!
//! The keys: a lock record is `owner/repo@ref` ([`super::method::lock_record_key`]),
//! its `folders` are keyed by the folder in the repository (`skillPath`
//! without `/SKILL.md`; looked up without regard to case); a git record is
//! the toplevel as [`crate::safefs::normalize`] writes it ([`git_key`]); a
//! plugin record is the plugin's asset id.
//!
//! A record is laid over an asset only when the facts it was made from
//! still hold, so an update made outside acm leaves no stale "outdated"
//! behind:
//!
//! - a lock-file skill compares the folder's sha in the record with the
//!   lock's `skillFolderHash` of now (equal: up to date), unless the lock
//!   entry was written after the check;
//! - a git working tree needs the same `HEAD` and branch as when it was
//!   checked;
//! - a plugin needs the same installed version.
//!
//! A record older than [`STALE_AFTER`] is still laid, marked `stale`.
//! The items inside a plugin show the state of their plugin.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{
    AssetsResponse, FailedCheck, GitFacts, LockFacts, PluginFacts, UpdateCode, UpdateInfo,
    UpdateMethod, UpdateState, UpdatesSummary,
};
use crate::paths::Paths;
use crate::safefs::normalize;
use crate::scan::gitdir::is_object_id;
use crate::scan::util::iso8601;
use crate::text::Text;
use crate::write::engine::{Applied, Expect, Plan, Snap};
use crate::write::subject::Subject;

use super::OutcomeKind;
use super::method::{lock_folder, lock_record_key, lock_ref, lock_ref_ok, lock_repo, short};

/// The version of `updates.json` this acm writes.
pub const VERSION: u32 = 1;

/// A larger `updates.json` is read as empty.
pub const MAX_BYTES: u64 = 256 * 1024;

/// A record older than this is shown as from the last check.
pub const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The whole of `updates.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub version: u32,
    #[serde(default)]
    pub github: GithubRecord,
    /// By `owner/repo@ref` (`@HEAD` without a ref).
    #[serde(default)]
    pub lock: BTreeMap<String, LockRecord>,
    /// By the normalised toplevel of the working tree ([`git_key`]).
    #[serde(default)]
    pub git: BTreeMap<String, GitRecord>,
    /// By asset id.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginRecord>,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            version: VERSION,
            github: GithubRecord::default(),
            lock: BTreeMap::new(),
            git: BTreeMap::new(),
            plugins: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRecord {
    /// acm does not ask GitHub before this time (ISO 8601).
    #[serde(default)]
    pub rate_limited_until: Option<String>,
}

/// One source repository (and ref) of lock-file skills.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockRecord {
    pub checked_at: String,
    /// The `sha` at the top of the tree listing.
    #[serde(default)]
    pub top: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    /// The tree sha of each skill folder (its path in the repository). A
    /// folder the check looked for and did not find has an empty sha.
    #[serde(default)]
    pub folders: BTreeMap<String, String>,
    /// The code of a failed check ([`crate::model::UpdateCode`] or
    /// `not_found`).
    #[serde(default)]
    pub error: Option<String>,
}

/// How a working tree's `HEAD` relates to its upstream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    Behind,
    Same,
    Ahead,
    Diverged,
    #[default]
    Unknown,
}

/// One git working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRecord {
    pub checked_at: String,
    /// `HEAD` when it was checked (the fingerprint).
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    /// The remote's host only (no user, no path).
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub remote_sha: Option<String>,
    #[serde(default)]
    pub relation: Relation,
    #[serde(default)]
    pub behind: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
}

/// What a plugin's newer version was compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Basis {
    /// The harness's local copy of the marketplace.
    #[default]
    LocalCopy,
    /// The official CLI's own answer (after an update by it).
    Cli,
}

/// One installed plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRecord {
    pub checked_at: String,
    /// The installed version when it was checked (the fingerprint).
    #[serde(default)]
    pub installed: Option<String>,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub basis: Basis,
    /// When the local copy of the marketplace was written.
    #[serde(default)]
    pub copy_date: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// The key of a working tree's record.
pub fn git_key(toplevel: &Path) -> String {
    normalize(toplevel)
}

/// Seconds since 1970 of an ISO 8601 time in UTC as acm and the tools
/// write it (`2026-01-02T03:04:05Z`, with or without `.sss`, or with
/// `+00:00`). `None` for anything else.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let body = s.strip_suffix('Z').or_else(|| s.strip_suffix("+00:00"))?;
    let (date, time) = body.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, day): (i64, i64, i64) = (
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
    );
    if d.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    let time = time.split('.').next()?;
    let mut t = time.split(':');
    let (hh, mm, ss): (i64, i64, i64) = (
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
    );
    if t.next().is_some() || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from 1970-01-01 (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Temporary files of [`Store::save`] get a number of their own.
static SAVES: AtomicU64 = AtomicU64::new(0);

impl Store {
    /// The stored checks. Read leniently: a missing, broken, too large or
    /// other-version file (or a link) is an empty store.
    pub fn load(paths: &Paths) -> Store {
        Store::read(&paths.updates_state()).unwrap_or_default()
    }

    fn read(file: &Path) -> Option<Store> {
        let m = std::fs::symlink_metadata(file).ok()?;
        if !m.is_file() || m.len() > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(file).ok()?;
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let store: Store = serde_json::from_slice(&bytes).ok()?;
        (store.version == VERSION).then_some(store)
    }

    /// Writes the store: a temporary file next to it, then a rename. Only
    /// `~/.acm` and its `cache` folder are made, and neither may be a link.
    pub fn save(&self, paths: &Paths) -> std::io::Result<()> {
        for dir in [paths.state_dir(), paths.cache_dir()] {
            match std::fs::symlink_metadata(&dir) {
                Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
                Ok(_) => {
                    return Err(std::io::Error::other(
                        "the folder of updates.json is a link or not a folder",
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&dir)?,
                Err(e) => return Err(e),
            }
        }
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(std::io::Error::other("updates.json would be too large"));
        }
        let file = paths.updates_state();
        let n = SAVES.fetch_add(1, Ordering::Relaxed);
        let tmp = paths
            .cache_dir()
            .join(format!(".updates.json.acm-{}-{n}.tmp", std::process::id()));
        let written = std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, &file));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }
}

// ---- the sentences of the stored codes -----------------------------------------

/// Why a check failed, from the code it stored (`not_found` and the older
/// `network` included).
pub fn problem_text(code: &str) -> Text {
    let code = match code {
        "network" => UpdateCode::FetchFailed.as_str(),
        c => c,
    };
    if code == "not_found" {
        return crate::text!(
            "取得元のリポジトリが見つかりません(非公開か、削除された可能性があります)",
            "The source repository was not found (it may be private or deleted)"
        );
    }
    match UpdateCode::parse(code) {
        Some(UpdateCode::RateLimited) => crate::text!(
            "GitHub の回数の上限に達しました",
            "GitHub’s rate limit is used up"
        ),
        Some(UpdateCode::FetchFailed) => {
            crate::text!("通信に失敗しました", "The connection failed")
        }
        Some(UpdateCode::TooLarge) => crate::text!(
            "取得元のファイルの一覧が大きすぎます",
            "The source’s file list is too large"
        ),
        Some(UpdateCode::FolderMissing) => crate::text!(
            "取得元に skill のフォルダーが見つかりません",
            "The skill’s folder was not found in its source"
        ),
        Some(UpdateCode::UpstreamChanged) => crate::text!(
            "取得の間に上流が変わりました",
            "The source changed while acm was fetching it"
        ),
        Some(UpdateCode::GitDetached) => crate::text!(
            "HEAD が枝の上にありません(分離 HEAD)",
            "HEAD is not on a branch (detached HEAD)"
        ),
        Some(UpdateCode::GitNoUpstream) => crate::text!(
            "枝に追跡先がありません",
            "The branch has no upstream branch"
        ),
        Some(UpdateCode::GitLocalUpstream) => {
            crate::text!("追跡先が手元の枝です", "The branch tracks a local branch")
        }
        Some(UpdateCode::GitUpstreamGone) => crate::text!(
            "追跡先の枝がリモートにありません",
            "The upstream branch is gone from the remote"
        ),
        Some(UpdateCode::GitAuth) => crate::text!(
            "git が認証を求めたため、止めました",
            "acm stopped because git asked for credentials"
        ),
        Some(UpdateCode::GitTimeout) => crate::text!(
            "git が時間内に終わりませんでした",
            "git did not finish in time"
        ),
        Some(UpdateCode::GitUnsafeDir) => crate::text!(
            "git がこのリポジトリの持ち主を信頼していません(safe.directory)",
            "git does not trust the owner of this repository (safe.directory)"
        ),
        Some(UpdateCode::GitLocked) => crate::text!(
            "リポジトリが使用中です(index.lock があります)",
            "The repository is in use (index.lock exists)"
        ),
        Some(UpdateCode::GitMissing) => crate::text!("git が見つかりません", "git was not found"),
        Some(UpdateCode::GitTooOld) => crate::text!(
            "git が古すぎます(2.40 以降が必要です)",
            "git is too old (2.40 or later is needed)"
        ),
        Some(UpdateCode::GitShallow) => crate::text!(
            "浅いクローンのため、確かめられません",
            "It is a shallow clone, so acm cannot check it"
        ),
        Some(UpdateCode::GitFailed) => crate::text!("git が失敗しました", "git failed"),
        _ => crate::text!(
            "確認の途中で問題が起きました",
            "Something went wrong during the check"
        ),
    }
}

fn dirty_reason() -> Text {
    crate::text!(
        "追跡しているファイルに未コミットの変更があるため、更新しません",
        "acm does not update it because tracked files have uncommitted changes"
    )
}

fn diverged_reason() -> Text {
    crate::text!(
        "履歴が分かれているため、早送りできません",
        "The histories have diverged, so it cannot fast-forward"
    )
}

// ---- laying the records over a scan ---------------------------------------------

/// What a record says about one asset.
struct Laid {
    state: UpdateState,
    checked_at: String,
}

fn same_text(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}

fn lay_lock(lock: &LockFacts, info: &mut UpdateInfo, store: &Store) -> Option<Laid> {
    let repo = lock_repo(lock)?;
    let git_ref = lock_ref(lock);
    if !lock_ref_ok(git_ref) {
        return None;
    }
    let rec = store.lock.get(&lock_record_key(&repo, git_ref))?;
    let folder = lock_folder(lock.skill_path.as_deref()?)?;
    let hash = lock.skill_folder_hash.as_deref()?;
    let upstream = rec
        .folders
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(&folder))
        .map(|(_, v)| v.as_str());
    let laid = |state| {
        Some(Laid {
            state,
            checked_at: rec.checked_at.clone(),
        })
    };
    // The folder the source had then is the one installed now: up to date
    // as of the check, however the lock entry got there.
    if let Some(sha) = upstream.filter(|s| s.eq_ignore_ascii_case(hash) && is_object_id(s)) {
        info.latest = Some(short(sha));
        info.problem = rec.error.as_deref().map(problem_text);
        return laid(UpdateState::Latest);
    }
    // Otherwise a lock entry written after the check (an update outside
    // acm) is something the record says nothing about.
    let written = lock.updated_at.as_deref().and_then(parse_time);
    if let (Some(w), Some(c)) = (written, parse_time(&rec.checked_at))
        && w > c
    {
        return None;
    }
    info.problem = rec.error.as_deref().map(problem_text);
    match upstream {
        Some(sha) if is_object_id(sha) => {
            info.latest = Some(short(sha));
            laid(UpdateState::Available)
        }
        Some(_) => {
            info.problem = Some(problem_text(UpdateCode::FolderMissing.as_str()));
            laid(UpdateState::Unchecked)
        }
        None if rec.error.is_some() => laid(UpdateState::Unchecked),
        None if rec.truncated => {
            info.problem = Some(problem_text(UpdateCode::TooLarge.as_str()));
            laid(UpdateState::Unchecked)
        }
        None => None,
    }
}

fn lay_git(g: &GitFacts, info: &mut UpdateInfo, store: &Store) -> Option<Laid> {
    let rec = store.git.get(&git_key(&g.toplevel))?;
    if !same_text(rec.head.as_deref(), g.head.as_deref()) || rec.branch != g.branch {
        return None;
    }
    let laid = |state| {
        Some(Laid {
            state,
            checked_at: rec.checked_at.clone(),
        })
    };
    match rec.error.as_deref() {
        None => {}
        Some(c) if c == UpdateCode::GitDirty.as_str() => {
            info.can_apply = false;
            info.reason = Some(dirty_reason());
        }
        Some(c) if c == UpdateCode::GitDiverged.as_str() || c == UpdateCode::GitAhead.as_str() => {}
        Some(c) => {
            info.problem = Some(problem_text(c));
            return laid(UpdateState::Unchecked);
        }
    }
    info.latest = rec.remote_sha.as_deref().map(short);
    let differs = !same_text(rec.remote_sha.as_deref(), g.head.as_deref());
    match rec.relation {
        Relation::Same | Relation::Ahead => laid(UpdateState::Latest),
        Relation::Behind => laid(UpdateState::Available),
        Relation::Diverged => {
            info.can_apply = false;
            info.reason = Some(diverged_reason());
            laid(UpdateState::Available)
        }
        Relation::Unknown if rec.remote_sha.is_none() => laid(UpdateState::Unchecked),
        Relation::Unknown if differs => laid(UpdateState::Available),
        Relation::Unknown => laid(UpdateState::Latest),
    }
}

fn lay_plugin(id: &str, p: &PluginFacts, info: &mut UpdateInfo, store: &Store) -> Option<Laid> {
    let rec = store.plugins.get(id)?;
    if !same_text(rec.installed.as_deref(), p.version.as_deref()) {
        return None;
    }
    let laid = |state| {
        Some(Laid {
            state,
            checked_at: rec.checked_at.clone(),
        })
    };
    if let Some(code) = &rec.error {
        info.problem = Some(problem_text(code));
        return laid(UpdateState::Unchecked);
    }
    info.latest = rec.latest.clone().or_else(|| rec.installed.clone());
    match rec.basis {
        Basis::Cli => laid(UpdateState::Latest),
        // A local copy that names another version: "outdated". The same
        // version is no proof of "up to date" (the copy may be old).
        Basis::LocalCopy => match (&rec.latest, &rec.installed) {
            (Some(l), i) if !same_text(Some(l), i.as_deref()) => laid(UpdateState::Available),
            _ => laid(UpdateState::Unchecked),
        },
    }
}

/// Lays the stored checks over a scan: the state, the versions, the time
/// of the check and why it failed, for the records whose facts still hold
/// (see the module docs). The items inside a plugin get their plugin's,
/// and the list gets the summary ([`AssetsResponse::updates`]).
pub fn overlay(resp: &mut AssetsResponse, store: &Store, now: SystemTime) {
    let now_s = secs(now);
    for a in &mut resp.assets {
        let crate::model::Asset {
            id,
            update,
            checked_at,
            update_info,
            upd,
            ..
        } = a;
        let Some(info) = update_info.as_mut().filter(|i| i.can_check) else {
            continue;
        };
        let laid = match info.method {
            Some(UpdateMethod::SkillLock) => {
                upd.lock.as_ref().and_then(|l| lay_lock(l, info, store))
            }
            Some(UpdateMethod::Git) => upd.git.as_ref().and_then(|g| lay_git(g, info, store)),
            Some(UpdateMethod::ClaudePlugin | UpdateMethod::CopilotPlugin) => upd
                .plugin
                .as_ref()
                .and_then(|p| lay_plugin(id, p, info, store)),
            _ => None,
        };
        if let Some(l) = laid {
            info.stale =
                parse_time(&l.checked_at).is_some_and(|c| now_s - c > STALE_AFTER.as_secs() as i64);
            *update = l.state;
            *checked_at = Some(l.checked_at);
        }
    }
    mirror_plugin_items(resp);
    resp.updates = Some(summary(resp, store, now_s));
}

/// The items inside a plugin show what is known of their plugin (they are
/// checked and updated with it).
fn mirror_plugin_items(resp: &mut AssetsResponse) {
    let plugins: HashMap<String, (UpdateState, Option<String>, Option<UpdateInfo>)> = resp
        .assets
        .iter()
        .filter(|a| a.kind == crate::model::Kind::Plugin)
        .map(|a| {
            (
                a.id.clone(),
                (a.update, a.checked_at.clone(), a.update_info.clone()),
            )
        })
        .collect();
    for a in &mut resp.assets {
        let Some(info) = a.update_info.as_mut() else {
            continue;
        };
        if info.method != Some(UpdateMethod::ViaPlugin) {
            continue;
        }
        let Some((state, checked, pinfo)) = info.parent.as_ref().and_then(|p| plugins.get(p))
        else {
            continue;
        };
        a.update = *state;
        a.checked_at = checked.clone();
        let p = pinfo.clone().unwrap_or_default();
        info.can_check = p.can_check;
        info.can_apply = false;
        info.reason = p.reason;
        info.current = p.current;
        info.latest = p.latest;
        info.problem = p.problem;
        info.stale = p.stale;
        info.network = p.network;
        info.origin = p.origin;
    }
}

/// The checks as a whole: when the last one ran, what a check of
/// everything asks, and the assets whose check failed.
fn summary(resp: &AssetsResponse, store: &Store, now_s: i64) -> UpdatesSummary {
    let times = store
        .lock
        .values()
        .map(|r| &r.checked_at)
        .chain(store.git.values().map(|r| &r.checked_at))
        .chain(store.plugins.values().map(|r| &r.checked_at));
    let last = times
        .filter_map(|t| parse_time(t).map(|s| (s, t)))
        .max_by_key(|(s, _)| *s);
    let mut repos: BTreeSet<String> = BTreeSet::new();
    let mut trees: BTreeSet<String> = BTreeSet::new();
    let mut failed = Vec::new();
    for a in &resp.assets {
        let Some(info) = &a.update_info else { continue };
        if info.method == Some(UpdateMethod::ViaPlugin) {
            continue;
        }
        if info.can_check {
            match info.method {
                Some(UpdateMethod::SkillLock) => {
                    if let Some(l) = &a.upd.lock
                        && let Some(repo) = lock_repo(l)
                    {
                        repos.insert(lock_record_key(&repo, lock_ref(l)));
                    }
                }
                Some(UpdateMethod::Git) => {
                    if let Some(g) = &a.upd.git {
                        trees.insert(git_key(&g.toplevel));
                    }
                }
                _ => {}
            }
        }
        if let Some(problem) = &info.problem {
            failed.push(FailedCheck {
                asset_id: a.id.clone(),
                name: a.name.clone(),
                problem: problem.clone(),
            });
        }
    }
    let until = store
        .github
        .rate_limited_until
        .clone()
        .filter(|u| parse_time(u).is_some_and(|t| t > now_s));
    UpdatesSummary {
        checked_at: last.map(|(_, t)| t.clone()),
        stale: last.is_some_and(|(s, _)| now_s - s > STALE_AFTER.as_secs() as i64),
        github_queries: repos.len() as u32,
        git_repos: trees.len() as u32,
        rate_limited_until: until,
        failed,
    }
}

// ---- after an applied update ------------------------------------------------------

/// The lock entry `key` of the lock file `bytes`, as facts.
fn lock_entry_of(bytes: &[u8], key: &str) -> Option<LockFacts> {
    let text = std::str::from_utf8(bytes).ok()?;
    let v: Value = crate::scan::jsonc::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let e = v.get("skills")?.get(key)?;
    let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
    Some(LockFacts {
        key: key.to_string(),
        source: s("source"),
        source_type: s("sourceType"),
        source_url: s("sourceUrl"),
        git_ref: s("ref"),
        skill_path: s("skillPath"),
        skill_folder_hash: s("skillFolderHash"),
        ..LockFacts::default()
    })
}

/// Records the result of an applied update plan (the asset is up to date
/// now), so the list says so without a new check. Runs under the same
/// lock as the checks. A failure to save is logged only.
pub fn record_applied(paths: &Paths, plan: &Plan, applied: &Applied) {
    let Some(Subject::Update(u)) = &plan.subject else {
        return;
    };
    let Some(now) = iso8601(SystemTime::now()) else {
        return;
    };
    let mut store = Store::load(paths);
    let changed = match u.method {
        UpdateMethod::SkillLock => record_lock(&mut store, plan, u, &now),
        UpdateMethod::Git => record_git(&mut store, plan, u, &now),
        UpdateMethod::ClaudePlugin | UpdateMethod::CopilotPlugin => {
            record_plugin(&mut store, plan, applied, &now)
        }
        UpdateMethod::ViaPlugin => false,
    };
    if changed && let Err(e) = store.save(paths) {
        log::warn!("更新の結果を保存できませんでした: {e}");
    }
}

/// The lock file as the plan wrote it: the folder's new sha.
fn record_lock(
    store: &mut Store,
    plan: &Plan,
    u: &crate::write::subject::UpdateSubject,
    now: &str,
) -> bool {
    let Some(undo) = &u.lock else {
        return false;
    };
    let after = plan
        .changes
        .iter()
        .find(|c| super::names::same(&c.path, &undo.file))
        .and_then(|c| match &c.after {
            Snap::File(b) => Some(b.as_slice()),
            _ => None,
        });
    let Some(entry) = after.and_then(|b| lock_entry_of(b, &undo.key)) else {
        return false;
    };
    let (Some(repo), Some(folder), Some(hash)) = (
        lock_repo(&entry),
        entry.skill_path.as_deref().and_then(lock_folder),
        entry.skill_folder_hash.clone(),
    ) else {
        return false;
    };
    let rec = store
        .lock
        .entry(lock_record_key(&repo, lock_ref(&entry)))
        .or_insert_with(|| LockRecord {
            checked_at: now.to_string(),
            ..LockRecord::default()
        });
    rec.folders.retain(|k, _| !k.eq_ignore_ascii_case(&folder));
    rec.folders.insert(folder, hash.to_ascii_lowercase());
    true
}

/// The working tree is at the commit of the fast-forward now.
fn record_git(
    store: &mut Store,
    plan: &Plan,
    u: &crate::write::subject::UpdateSubject,
    now: &str,
) -> bool {
    let Some((toplevel, branch, to)) = plan.commands.iter().find_map(|c| match &c.expect {
        Expect::GitFastForward {
            toplevel,
            branch,
            to,
            ..
        } => Some((toplevel, branch, to)),
        _ => None,
    }) else {
        return false;
    };
    let key = git_key(toplevel);
    let before = store.git.get(&key).cloned().unwrap_or_default();
    store.git.insert(
        key,
        GitRecord {
            checked_at: now.to_string(),
            head: Some(to.to_ascii_lowercase()),
            branch: Some(branch.clone()),
            remote: before
                .remote
                .or_else(|| u.git.as_ref().map(|g| g.remote.clone())),
            host: before
                .host
                .or_else(|| u.git.as_ref().map(|g| g.host.clone())),
            remote_sha: Some(to.to_ascii_lowercase()),
            relation: Relation::Same,
            behind: Some(0),
            error: None,
        },
    );
    true
}

/// The official CLI said the plugin is at this version now.
fn record_plugin(store: &mut Store, plan: &Plan, applied: &Applied, now: &str) -> bool {
    let (Some(id), Some(o)) = (&plan.asset_id, &applied.outcome) else {
        return false;
    };
    if !matches!(o.kind, OutcomeKind::Updated | OutcomeKind::UpToDate) {
        return false;
    }
    let Some(version) = o.to.clone() else {
        return false;
    };
    store.plugins.insert(
        id.clone(),
        PluginRecord {
            checked_at: now.to_string(),
            installed: Some(version.clone()),
            latest: Some(version),
            basis: Basis::Cli,
            copy_date: None,
            error: None,
        },
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-01-01T00:00:00Z"), Some(1_767_225_600));
        assert_eq!(parse_time("2026-01-01T00:00:00.123Z"), Some(1_767_225_600));
        assert_eq!(parse_time("2026-01-01T00:00:00+00:00"), Some(1_767_225_600));
        assert_eq!(parse_time("2024-02-29T12:00:00Z"), Some(1_709_208_000));
        assert_eq!(parse_time("2026-01-01T00:00:00"), None);
        assert_eq!(parse_time("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_time("x"), None);
        let now = SystemTime::now();
        assert_eq!(parse_time(&iso8601(now).unwrap()), Some(secs(now)));
    }

    #[test]
    fn every_code_has_a_sentence() {
        for c in UpdateCode::ALL {
            let t = problem_text(c.as_str());
            assert!(!t.ja().is_empty() && !t.en().is_empty());
        }
        assert_eq!(problem_text("network"), problem_text("fetch_failed"));
        assert_ne!(problem_text("not_found"), problem_text("x"));
    }
}
