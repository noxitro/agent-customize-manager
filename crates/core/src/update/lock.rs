//! Shared skills that the skills tool installed from GitHub (P5,
//! `.skill-lock.json`).
//!
//! A check asks GitHub for the file list of the source (one request per
//! repository and ref, `GET /repos/{o}/{r}/git/trees/{ref}?recursive=1`,
//! reused for [`REUSE`]) and compares the skill folder's tree sha with the
//! lock's `skillFolderHash` ([`check`], read back by [`verdict`]). The
//! default branch uses the URL and cache of the marketplace's skill
//! repositories, so both share one ETag.
//!
//! A plan ([`plan`]) gets the new file list and the one of the installed
//! version (by its tree sha, cached for good), checks every name and mode
//! of both and builds each folder's tree again from its entries (its SHA-1
//! must be the listed one, [`super::gitobj`]). It compares the files here
//! with both lists (a copy with Windows line endings counts as unchanged),
//! fetches the files that change from `raw.githubusercontent.com` pinned to
//! the commit (each checked against its blob sha, once more by the ref when
//! it differs), and lists them as file changes of the canonical folder
//! (`Plan::dir_roots`). The lock file comes last, with three values edited
//! in place: `skillFolderHash`, `updatedAt`, and `commit` removed.
//!
//! What it leaves alone, unlike the skills tool (which removes the folder
//! first): files added here, files the source removed but that were
//! changed here, `metadata.json`, `.git`, `__pycache__`, `__pypackages__`
//! (by exact name, at any depth) and the `.env` files acm never reads. A
//! file changed here that the source changed too is overwritten, and the
//! plan names it (decision 16; the backup can restore it).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::market::cache::{Cache, FOREVER, Got};
use crate::market::model::SourceId;
use crate::market::net::{Fetch, FetchError, FetchOutcome, FetchRequest, MAX_BODY_BYTES};
use crate::market::text::{github_repo_of, is_owner_repo, line};
use crate::model::{
    Asset, AssetsResponse, HarnessId, LockFacts, UpdateCode, UpdateMethod, UpdateState,
};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::frontmatter::{self, Parsed};
use crate::scan::util::{Display, iso8601};
use crate::text::{self, Text};
use crate::write::engine::{self, Change, Format, Plan, PlanKind, Role, Snap, WriteError};
use crate::write::jsonc_edit::Seg;
use crate::write::subject::{LockUndo, Subject, UpdateSubject};
use crate::write::value_ops::{JsonWork, ordered_eq};

use super::gitobj::{self, Mode, Oid, TreeEntry};
use super::names;
use super::state::{LockRecord, Store};
use super::{
    CheckCtx, CheckPart, FolderInfo, GithubBase, GithubRate, NetworkUse, UndoScope, UpdateError,
    UpdatePlanInfo,
};

/// The version of `.skill-lock.json` acm reads.
pub const LOCK_VERSION: u64 = 3;
/// A file list fetched this recently is used again without asking.
pub const REUSE: Duration = Duration::from_secs(5 * 60);
/// The largest file an update writes (a response is at most this).
pub const MAX_FILE_BYTES: usize = MAX_BODY_BYTES;
/// The most files one update creates, changes and removes.
pub const MAX_CHANGED_FILES: usize = 300;
/// The most bytes (old and new states) one update plan holds.
pub const MAX_HELD_BYTES: usize = 8 * 1024 * 1024;
/// The most parts a path in the skill folder may have.
pub const MAX_DEPTH: usize = 8;
/// The longest path in the skill folder (characters).
pub const MAX_PATH_CHARS: usize = 200;
/// Files fetched at the same time.
pub const FETCH_AT_ONCE: usize = 4;
/// The value of a folder in [`LockRecord::folders`] when the source's list
/// does not have it (`folder_missing`).
pub const MISSING: &str = "";

/// Files neither written nor removed, at any depth (exact name).
const EXCLUDED_FILES: [&str; 1] = ["metadata.json"];
/// Folders neither written nor removed, at any depth (exact name).
const EXCLUDED_DIRS: [&str; 3] = [".git", "__pycache__", "__pypackages__"];
/// The start of a Git LFS pointer file.
const LFS_POINTER: &[u8] = b"version https://git-lfs.github.com/spec/";
/// Extensions of files that can run.
const EXEC_EXT: [&str; 8] = ["sh", "ps1", "cmd", "bat", "py", "js", "ts", "exe"];
/// The most entries read from the skill folder here.
const MAX_LOCAL_ENTRIES: usize = 5_000;
/// Folders here deeper than this are not read (nothing upstream is).
const MAX_LOCAL_DEPTH: usize = 16;

// ---- where a skill comes from ---------------------------------------------------

/// Where the skill of a lock entry comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockSource {
    pub owner: String,
    pub repo: String,
    /// `ref`; `None` for the default branch (`HEAD`).
    pub git_ref: Option<String>,
    /// The skill's folder in the repository (`skillPath` without its
    /// `/SKILL.md`).
    pub folder: String,
    /// The name of its `SKILL.md`, as `skillPath` writes it.
    pub skill_file: String,
}

impl LockSource {
    /// `owner/repo`
    pub fn repo_slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    /// The ref asked for: its own, or `HEAD`.
    pub fn ref_or_head(&self) -> &str {
        self.git_ref.as_deref().unwrap_or("HEAD")
    }

    /// The key of its record in `updates.json`: `owner/repo@ref`.
    pub fn record_key(&self) -> String {
        format!("{}@{}", self.repo_slug(), self.ref_or_head())
    }
}

/// `true` for a ref acm puts in a URL: `[A-Za-z0-9._-]`, not starting with
/// `-` or `.`, no `..` (a ref with `/` is not tried).
fn safe_ref(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 200
        && !r.starts_with(['-', '.'])
        && !r.contains("..")
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Where the skill of `f` comes from, or why acm does not check it.
pub fn source_of(f: &LockFacts) -> Result<LockSource, Text> {
    if f.version != Some(LOCK_VERSION) {
        return Err(crate::text!(
            "ロックファイルの版が 3 ではないため、acm では確かめません",
            "acm does not check it because the lock file is not version 3"
        ));
    }
    if !f
        .source_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("github"))
    {
        return Err(crate::text!(
            "skills ツールが GitHub から入れたものではないため、acm では確かめません",
            "acm does not check it because the skills tool did not install it from GitHub"
        ));
    }
    let slug = f
        .source
        .as_deref()
        .filter(|s| is_owner_repo(s))
        .map(str::to_string)
        .or_else(|| f.source_url.as_deref().and_then(github_repo_of));
    let Some((owner, repo)) = slug.as_deref().and_then(|s| s.split_once('/')) else {
        return Err(crate::text!(
            "取得元のリポジトリが分からないため、acm では確かめません",
            "acm does not check it because its source repository is not known"
        ));
    };
    if !f
        .skill_folder_hash
        .as_deref()
        .is_some_and(|h| gitobj::parse_hex(h).is_some())
    {
        return Err(crate::text!(
            "ロックファイルのハッシュが想定した形ではないため、acm では確かめません",
            "acm does not check it because the hash in the lock file is not in the form acm knows"
        ));
    }
    let Some(path) = f.skill_path.as_deref().filter(|p| !p.is_empty()) else {
        return Err(crate::text!(
            "ロックファイルに取得元での skill の場所が無いため、acm では確かめません",
            "acm does not check it because the lock file does not say where the skill is in its source"
        ));
    };
    let (folder, file) = match path.rsplit_once('/') {
        Some((dir, file)) => (dir, file),
        None => ("", path),
    };
    if !file.eq_ignore_ascii_case("SKILL.md") {
        return Err(crate::text!(
            "ロックファイルの skill の場所が SKILL.md を指していないため、acm では確かめません",
            "acm does not check it because the place of the skill in the lock file is not a SKILL.md"
        ));
    }
    if folder.is_empty() {
        return Err(crate::text!(
            "リポジトリの最上位にある skill は、acm ではまだ確かめません",
            "acm does not check a skill at the top of its repository yet"
        ));
    }
    if let Err(bad) = names::check_relative(folder) {
        return Err(bad.text(folder));
    }
    let git_ref = match f.git_ref.as_deref() {
        None | Some("") => None,
        Some(r) if safe_ref(r) => Some(r.to_string()),
        Some(_) => {
            return Err(crate::text!(
                "ref に acm が扱わない文字があるため、acm では確かめません",
                "acm does not check it because its ref holds characters acm does not handle"
            ));
        }
    };
    Ok(LockSource {
        owner: owner.to_string(),
        repo: repo.to_string(),
        git_ref,
        folder: folder.to_string(),
        skill_file: file.to_string(),
    })
}

/// `true` when `p` or a folder on the way to it is a link (as
/// [`engine::check_path`] sees it).
fn behind_link(p: &Path) -> bool {
    p.ancestors()
        .take_while(|a| a.parent().is_some())
        .any(|a| std::fs::symlink_metadata(a).is_ok_and(|m| m.file_type().is_symlink()))
}

/// Why acm does not update the skill of `f` although it can check it, or
/// `None`. Reads only file attributes.
pub fn apply_refusal(paths: &Paths, f: &LockFacts) -> Option<Text> {
    if f.install_mode
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("copy"))
    {
        return Some(crate::text!(
            "写しとして入れた skill のため、acm では更新できません",
            "acm cannot update it because it was installed as a copy"
        ));
    }
    if f.skill_name.as_deref().is_some_and(|n| !n.is_empty()) {
        return Some(crate::text!(
            "別名で入れた skill のため、acm では更新できません",
            "acm cannot update it because it was installed under another name"
        ));
    }
    let locks: Vec<PathBuf> = paths
        .skill_lock_locations()
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect();
    if locks.len() > 1 {
        return Some(crate::text!(
            "ロックファイルが 2 か所にあり、skills ツールがどちらを使うか分からないため、acm では更新できません",
            "acm cannot update it because there are lock files in two places and acm cannot tell which one the skills tool uses"
        ));
    }
    if !names::same(&f.file, &paths.skill_lock()) {
        return Some(crate::text!(
            "ロックファイルが acm の読む場所に無いため、acm では更新できません",
            "acm cannot update it because the lock file is not where acm reads it"
        ));
    }
    if behind_link(&f.file) {
        return Some(crate::text!(
            "ロックファイルがリンクか、リンクの先にあるため、acm では更新できません",
            "acm cannot update it because the lock file is a link or behind one"
        ));
    }
    let under_shared = f
        .folder
        .parent()
        .is_some_and(|p| names::same(p, &paths.shared_skills()));
    if !under_shared {
        return Some(crate::text!(
            "skill のフォルダーが共有のフォルダーの直下に無いため、acm では更新できません",
            "acm cannot update it because its folder is not directly in the shared skill folder"
        ));
    }
    if behind_link(&f.folder) {
        return Some(crate::text!(
            "skill のフォルダーがリンクか、リンクの先にあるため、acm では更新できません",
            "acm cannot update it because its folder is a link or behind one"
        ));
    }
    if std::fs::symlink_metadata(f.folder.join(".git")).is_ok() {
        return Some(crate::text!(
            "skill のフォルダーに .git があるため、acm では更新できません",
            "acm cannot update it because its folder holds .git"
        ));
    }
    None
}

/// The facts of one entry of a lock file (`skills.<key>`), as the scan
/// keeps them ([`crate::model::UpdateFacts::lock`]). `version` is the
/// file's, `folder` the canonical skill folder.
pub fn entry_facts(
    file: &Path,
    version: Option<u64>,
    key: &str,
    entry: &Value,
    folder: PathBuf,
) -> LockFacts {
    let s = |k: &str| entry.get(k).and_then(Value::as_str).map(str::to_string);
    LockFacts {
        file: file.to_path_buf(),
        key: key.to_string(),
        version,
        source: s("source"),
        source_type: s("sourceType"),
        source_url: s("sourceUrl"),
        git_ref: s("ref"),
        commit: s("commit"),
        skill_path: s("skillPath"),
        skill_name: s("skillName"),
        skill_folder_hash: s("skillFolderHash"),
        install_mode: s("installMode"),
        plugin_name: s("pluginName"),
        updated_at: s("updatedAt"),
        folder,
    }
}

// ---- GitHub's file lists ---------------------------------------------------------

/// `{api}/repos/{owner/repo}/git/trees/{tree}?recursive=1`: the file list
/// of a ref or of a tree sha. With the production base and `HEAD` it is the
/// URL of the marketplace's skill repositories.
pub fn tree_url(base: &GithubBase, repo: &str, tree: &str) -> String {
    format!("{}/repos/{repo}/git/trees/{tree}?recursive=1", base.api)
}

/// `{raw}/{owner}/{repo}/{at}/{folder}/{rel}`, every part percent-encoded.
fn raw_url(base: &GithubBase, src: &LockSource, at: &str, rel: &str) -> Option<String> {
    let mut u = url::Url::parse(&format!("{}/", base.raw)).ok()?;
    u.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend([src.owner.as_str(), src.repo.as_str(), at])
        .extend(src.folder.split('/'))
        .extend(rel.split('/'));
    Some(u.to_string())
}

/// One entry of GitHub's file list of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeItem {
    pub path: String,
    /// As GitHub writes it (`100644`, `040000`, ...).
    pub mode: String,
    /// `blob`, `tree` or `commit`.
    pub kind: String,
    pub sha: String,
    pub size: Option<u64>,
}

/// GitHub's answer to a recursive file list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeList {
    /// The `sha` at the top: the commit when the list was asked by a ref
    /// (measured; GitHub does not document it), the tree itself when asked
    /// by its sha.
    pub sha: String,
    pub truncated: bool,
    pub items: Vec<TreeItem>,
}

/// An answer GitHub did not give in the shape acm knows.
fn shape() -> Text {
    crate::text!(
        "GitHub の応答が想定した形ではありません",
        "GitHub’s answer is not in a form acm knows"
    )
}

/// Reads a recursive file list: the top `sha`, `truncated` and every
/// entry's `path`, `mode`, `type`, `sha` and `size`. Any entry without
/// one of the first four is a shape acm does not know.
pub fn parse_tree(body: &str) -> Result<TreeList, Text> {
    let v: Value = serde_json::from_str(body).map_err(|_| shape())?;
    let sha = v
        .get("sha")
        .and_then(Value::as_str)
        .filter(|s| gitobj::parse_hex(s).is_some())
        .ok_or_else(shape)?
        .to_ascii_lowercase();
    let truncated = v.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let tree = v.get("tree").and_then(Value::as_array).ok_or_else(shape)?;
    let mut items = Vec::with_capacity(tree.len());
    for e in tree {
        let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
        let (Some(path), Some(mode), Some(kind), Some(sha)) =
            (s("path"), s("mode"), s("type"), s("sha"))
        else {
            return Err(shape());
        };
        items.push(TreeItem {
            path,
            mode,
            kind,
            sha: sha.to_ascii_lowercase(),
            size: e.get("size").and_then(Value::as_u64),
        });
    }
    Ok(TreeList {
        sha,
        truncated,
        items,
    })
}

/// The tree sha of the folder `folder` in a list (an entry of type `tree`
/// and mode `040000` at exactly that path).
fn folder_sha<'a>(list: &'a TreeList, folder: &str) -> Option<&'a str> {
    list.items
        .iter()
        .find(|i| i.path == folder && i.kind == "tree" && Mode::parse(&i.mode) == Some(Mode::Tree))
        .map(|i| i.sha.as_str())
}

// ---- the stored checks -----------------------------------------------------------

/// When acm may ask GitHub again, if a rate limit says it may not yet.
pub fn rate_limited_until(store: &Store, now: SystemTime) -> Option<SystemTime> {
    let until = parse_iso(store.github.rate_limited_until.as_deref()?)?;
    (until > now).then_some(until)
}

/// What the stored checks say about the skill of `f`
/// ([`crate::update::state::overlay`] lays it over the list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockVerdict {
    /// `available`, `latest`, or `unchecked` (no answer for this folder).
    pub state: UpdateState,
    /// The newer version (7 digits) when there is one.
    pub latest: Option<String>,
    /// The code of the last failed check ([`UpdateCode`] or `not_found`).
    pub error: Option<String>,
    pub checked_at: Option<String>,
}

/// The stored check of the skill of `f`, compared with its lock entry as
/// it is now (an update outside acm changes `skillFolderHash`, so an old
/// "outdated" does not stay). `None` when nothing was stored for it.
pub fn verdict(f: &LockFacts, store: &Store) -> Option<LockVerdict> {
    let src = source_of(f).ok()?;
    let rec = store.lock.get(&src.record_key())?;
    let mine = f.skill_folder_hash.as_deref().unwrap_or_default();
    let (state, latest, error) = match rec.folders.get(&src.folder).map(String::as_str) {
        Some(MISSING) => (
            UpdateState::Unchecked,
            None,
            rec.error
                .clone()
                .or_else(|| Some(UpdateCode::FolderMissing.as_str().to_string())),
        ),
        Some(sha) if sha.eq_ignore_ascii_case(mine) => {
            (UpdateState::Latest, None, rec.error.clone())
        }
        Some(sha) => (
            UpdateState::Available,
            Some(gitobj::short(sha)),
            rec.error.clone(),
        ),
        None if rec.error.is_some() => (UpdateState::Unchecked, None, rec.error.clone()),
        None => return None,
    };
    Some(LockVerdict {
        state,
        latest,
        error,
        checked_at: Some(rec.checked_at.clone()).filter(|s| !s.is_empty()),
    })
}

/// What a check of `n` repositories asks over the network (said before it
/// runs, `UpdateInfo::network`).
pub fn asks_github(n: u32) -> Text {
    if n == 1 {
        crate::text!(
            "GitHub(api.github.com)に 1 回問い合わせます",
            "acm asks GitHub (api.github.com) once"
        )
    } else {
        crate::text!(
            "GitHub(api.github.com)に {n} 回問い合わせます",
            "acm asks GitHub (api.github.com) {n} times",
            n = n,
        )
    }
}

/// Why the last check of a lock-file skill failed, from its stored code.
pub fn problem(code: &str) -> Option<Text> {
    let t = match UpdateCode::parse(code) {
        Some(UpdateCode::RateLimited) => crate::text!(
            "GitHub の回数の上限に達したため、確認できませんでした",
            "acm could not check it because GitHub’s rate limit is used up"
        ),
        Some(UpdateCode::FetchFailed) => crate::text!(
            "GitHub から取得できなかったため、確認できませんでした",
            "acm could not check it because it could not get the list from GitHub"
        ),
        Some(UpdateCode::TooLarge) => crate::text!(
            "取得元のファイルが多すぎて GitHub が一覧の一部しか返さないため、確認できませんでした",
            "acm could not check it because the source has so many files that GitHub returns only part of the list"
        ),
        Some(UpdateCode::FolderMissing) => crate::text!(
            "取得元に、この skill のフォルダーが見つかりません",
            "The folder of this skill was not found in the source"
        ),
        _ if code == "not_found" => crate::text!(
            "取得元のリポジトリが GitHub に見つかりません(非公開か、削除された可能性があります)",
            "The source repository was not found on GitHub (it may be private or deleted)"
        ),
        _ => return None,
    };
    Some(t)
}

/// Records that the check of `key` failed with `code`; what an earlier
/// check found stays (the list keeps its last answer and says why it is
/// not newer).
fn record_failure(store: &mut Store, key: &str, code: &str, now: &str) {
    let mut rec = store.lock.get(key).cloned().unwrap_or_else(|| LockRecord {
        checked_at: now.to_string(),
        ..LockRecord::default()
    });
    rec.error = Some(code.to_string());
    store.lock.insert(key.to_string(), rec);
}

/// Records a list of `key`: the tree sha of every folder asked now or
/// before ([`MISSING`] for one it does not have).
fn record_list(store: &mut Store, key: &str, list: &TreeList, asked: &[String], now: &str) {
    let mut folders: BTreeMap<String, String> = BTreeMap::new();
    let before = store
        .lock
        .get(key)
        .map(|r| r.folders.keys().cloned().collect::<Vec<_>>());
    for f in asked.iter().cloned().chain(before.unwrap_or_default()) {
        let sha = folder_sha(list, &f).unwrap_or(MISSING).to_string();
        folders.insert(f, sha);
    }
    store.lock.insert(
        key.to_string(),
        LockRecord {
            checked_at: now.to_string(),
            top: Some(list.sha.clone()),
            truncated: false,
            folders,
            error: None,
        },
    );
}

/// The code a failed request leaves in a record.
fn failure_code(e: &FetchError) -> &'static str {
    match e {
        FetchError::NotFound => "not_found",
        FetchError::TooLarge => UpdateCode::TooLarge.as_str(),
        FetchError::RateLimited { .. } => UpdateCode::RateLimited.as_str(),
        _ => UpdateCode::FetchFailed.as_str(),
    }
}

/// What a rate limit tells the report: none left, and when it is reset.
fn rate_of(e: &FetchError, until: SystemTime) -> GithubRate {
    let remaining = match e {
        FetchError::RateLimited { remaining, .. } => remaining.or(Some(0)),
        _ => Some(0),
    };
    GithubRate {
        remaining,
        reset_at: iso8601(until),
    }
}

/// Checks the lock-file skills `targets` (one request per repository and
/// ref) and records what it found in `store`. Stops asking GitHub when its
/// rate limit is used up (and until it is reset, also in later checks), and
/// between repositories when the check is cancelled. Without a `fetcher`
/// every repository is recorded as `fetch_failed`.
pub async fn check<F: Fetch>(
    ctx: &CheckCtx<'_>,
    fetcher: Option<&F>,
    targets: &[&Asset],
    store: &mut Store,
    part: &mut CheckPart,
) {
    let now = iso8601(ctx.now).unwrap_or_default();
    let mut groups: BTreeMap<String, (LockSource, Vec<String>)> = BTreeMap::new();
    for a in targets {
        let Some(src) = a.upd.lock.as_ref().and_then(|f| source_of(f).ok()) else {
            continue;
        };
        let g = groups
            .entry(src.record_key())
            .or_insert_with(|| (src.clone(), Vec::new()));
        if !g.1.contains(&src.folder) {
            g.1.push(src.folder.clone());
        }
    }
    let cache = Cache::new(ctx.paths.cache_dir());
    let mut limited = rate_limited_until(store, ctx.now);
    if let Some(until) = limited {
        part.github = Some(rate_of(&FetchError::rate_limited(403), until));
    }
    for (key, (src, folders)) in groups {
        if ctx.cancelled() {
            break;
        }
        if limited.is_some() {
            record_failure(store, &key, UpdateCode::RateLimited.as_str(), &now);
            continue;
        }
        let Some(fetcher) = fetcher else {
            record_failure(store, &key, UpdateCode::FetchFailed.as_str(), &now);
            continue;
        };
        let url = tree_url(ctx.github, &src.repo_slug(), src.ref_or_head());
        let got = cache
            .fetch_within(
                fetcher,
                SourceId::SkillRepos.slug(),
                &url,
                ctx.now,
                REUSE,
                false,
            )
            .await;
        // A copy kept because the network failed is not an answer: the
        // failure is.
        let got = match got {
            Ok(c) if c.got == Got::Stale => Err(c.error.unwrap_or(FetchError::Network)),
            other => other,
        };
        match got {
            Ok(c) => match parse_tree(&c.body) {
                Ok(list) if list.truncated => {
                    record_failure(store, &key, UpdateCode::TooLarge.as_str(), &now);
                }
                Ok(list) => {
                    store.github.rate_limited_until = None;
                    record_list(store, &key, &list, &folders, &now);
                }
                Err(_) => record_failure(store, &key, UpdateCode::FetchFailed.as_str(), &now),
            },
            Err(e) => {
                if let Some(until) = e.retry_at(ctx.now) {
                    store.github.rate_limited_until = iso8601(until);
                    part.github = Some(rate_of(&e, until));
                    limited = Some(until);
                    log::warn!("GitHub の回数の上限に達しました({key})");
                }
                record_failure(store, &key, failure_code(&e), &now);
            }
        }
    }
}

// ---- a verified folder -------------------------------------------------------------

/// A file of a verified folder list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Blob {
    mode: Mode,
    id: Oid,
    size: Option<u64>,
}

/// A folder's file list, every name and mode checked and every level of
/// its tree built again from its entries.
#[derive(Debug, Clone, Default)]
struct Folder {
    /// Files by path relative to the folder (`/`).
    files: BTreeMap<String, Blob>,
    /// Folders by path relative to the folder.
    dirs: BTreeSet<String>,
}

impl Folder {
    /// Every path (files and folders), lower case → as written.
    fn lower(&self) -> HashMap<String, &str> {
        self.files
            .keys()
            .chain(self.dirs.iter())
            .map(|p| (p.to_lowercase(), p.as_str()))
            .collect()
    }
}

fn unsupported(t: Text) -> UpdateError {
    UpdateError::Write(WriteError::Unsupported(t))
}

/// `name` from a source, on one short line for a sentence.
fn shown_name(name: &str) -> String {
    line(name, 120)
}

/// Checks the entries of a folder's list (paths relative to it) and builds
/// every level of its tree again: each folder's SHA-1 must be its listed
/// sha, the folder's own `sha` at the top.
fn verify_folder(items: &[TreeItem], sha: &str) -> Result<Folder, UpdateError> {
    let mut out = Folder::default();
    let mut listed: HashMap<String, Oid> = HashMap::new();
    let mut children: BTreeMap<String, Vec<TreeEntry>> = BTreeMap::new();
    let mut lower: HashMap<String, &str> = HashMap::new();
    for it in items {
        let name = shown_name(&it.path);
        let Some(mode) = Mode::parse(&it.mode) else {
            return Err(unsupported(crate::text!(
                "取得元の「{name}」の種類(mode {mode})は、acm では扱いません",
                "acm does not handle the kind of “{name}” in the source (mode {mode})",
                name = name,
                mode = shown_name(&it.mode),
            )));
        };
        match mode {
            Mode::Link => {
                return Err(UpdateError::Write(WriteError::Link(crate::text!(
                    "取得元の「{name}」はリンクのため、acm では更新できません",
                    "acm cannot update it because “{name}” in the source is a link",
                    name = name,
                ))));
            }
            Mode::Gitlink => {
                return Err(unsupported(crate::text!(
                    "取得元の「{name}」は別のリポジトリ(submodule)のため、acm では更新できません",
                    "acm cannot update it because “{name}” in the source is another repository (a submodule)",
                    name = name,
                )));
            }
            _ => {}
        }
        let Some(id) = gitobj::parse_hex(&it.sha).filter(|_| it.kind == mode.kind()) else {
            return Err(UpdateError::refused(UpdateCode::NotUpdatable, shape()));
        };
        names::check_relative(&it.path).map_err(|bad| unsupported(bad.text(&it.path)))?;
        if let Some(other) = lower.insert(it.path.to_lowercase(), &it.path) {
            return Err(unsupported(crate::text!(
                "取得元に、大文字と小文字だけが違う名前(「{a}」と「{b}」)があるため、acm では更新できません",
                "acm cannot update it because the source has names that differ only in case (“{a}” and “{b}”)",
                a = shown_name(other),
                b = name,
            )));
        }
        let (parent, leaf) = match it.path.rsplit_once('/') {
            Some((p, l)) => (p.to_string(), l),
            None => (String::new(), it.path.as_str()),
        };
        children.entry(parent).or_default().push(TreeEntry {
            mode,
            name: leaf.to_string(),
            id,
        });
        if mode == Mode::Tree {
            listed.insert(it.path.clone(), id);
            out.dirs.insert(it.path.clone());
            children.entry(it.path.clone()).or_default();
        } else {
            out.files.insert(
                it.path.clone(),
                Blob {
                    mode,
                    id,
                    size: it.size,
                },
            );
        }
    }
    let top = gitobj::parse_hex(sha)
        .ok_or_else(|| UpdateError::refused(UpdateCode::NotUpdatable, shape()))?;
    listed.insert(String::new(), top);
    for (dir, entries) in &children {
        // A folder whose own entry is missing: the list is not whole.
        let Some(want) = listed.get(dir) else {
            return Err(UpdateError::refused(UpdateCode::NotUpdatable, shape()));
        };
        if gitobj::tree_id(entries) != *want {
            return Err(UpdateError::refused(
                UpdateCode::NotUpdatable,
                crate::text!(
                    "取得元のファイルの一覧が、そのフォルダーのハッシュと一致しません",
                    "The source’s file list does not match the hash of its folder"
                ),
            ));
        }
    }
    if items.is_empty() && top != gitobj::tree_id(&[]) {
        return Err(UpdateError::refused(UpdateCode::NotUpdatable, shape()));
    }
    Ok(out)
}

/// The entries of `list` inside the repository folder `folder`, with
/// paths relative to it.
fn inside_folder(list: &TreeList, folder: &str) -> Vec<TreeItem> {
    let prefix = format!("{folder}/");
    list.items
        .iter()
        .filter_map(|i| {
            let rel = i.path.strip_prefix(&prefix)?;
            Some(TreeItem {
                path: rel.to_string(),
                ..i.clone()
            })
        })
        .collect()
}

/// `true` for a path an update never writes or removes.
fn excluded(rel: &str) -> bool {
    let mut parts = rel.split('/').peekable();
    while let Some(p) = parts.next() {
        if EXCLUDED_DIRS.contains(&p) {
            return true;
        }
        if parts.peek().is_none() && EXCLUDED_FILES.contains(&p) {
            return true;
        }
    }
    false
}

/// `.env` or `.env.<anything>` (any case), which acm never reads or writes.
fn is_env(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    name == ".env" || name.starts_with(".env.")
}

/// `true` for a file that can run (by its extension or its mode).
fn runnable(rel: &str, mode: Mode) -> bool {
    mode == Mode::Exec
        || rel
            .rsplit_once('.')
            .is_some_and(|(_, ext)| EXEC_EXT.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The folders on the way to `rel` (`a`, `a/b` for `a/b/c`).
fn ancestors(rel: &str) -> impl Iterator<Item = &str> {
    rel.match_indices('/').map(move |(i, _)| &rel[..i])
}

// ---- the skill folder here -----------------------------------------------------------

/// What is in the skill folder here (links are not followed).
#[derive(Debug, Default)]
struct Local {
    files: BTreeMap<String, PathBuf>,
    dirs: BTreeSet<String>,
    links: BTreeSet<String>,
    /// Every path, lower case → as written.
    lower: HashMap<String, String>,
}

fn walk(paths: &Paths, root: &Path) -> Result<Local, UpdateError> {
    let shown = |p: &Path| Display::new(paths.home()).path(p);
    let mut out = Local::default();
    let mut todo: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 1)];
    let mut count = 0usize;
    while let Some((dir, prefix, depth)) = todo.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|_| {
            UpdateError::Write(WriteError::Io(text::common::read_failed(&shown(&dir))))
        })?;
        for e in rd {
            let e = e.map_err(|_| {
                UpdateError::Write(WriteError::Io(text::common::read_failed(&shown(&dir))))
            })?;
            count += 1;
            if count > MAX_LOCAL_ENTRIES {
                return Err(UpdateError::refused(
                    UpdateCode::TooLarge,
                    crate::text!(
                        "手元の skill のフォルダーにファイルが多すぎるため、acm では更新できません",
                        "acm cannot update it because the skill’s folder here holds too many files"
                    ),
                ));
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let Ok(ft) = e.file_type() else {
                return Err(UpdateError::Write(WriteError::Io(
                    text::common::read_failed(&shown(&e.path())),
                )));
            };
            if ft.is_symlink() {
                out.links.insert(rel.clone());
            } else if ft.is_dir() {
                out.dirs.insert(rel.clone());
                if !EXCLUDED_DIRS.contains(&name.as_str()) && depth < MAX_LOCAL_DEPTH {
                    todo.push((e.path(), rel.clone(), depth + 1));
                }
            } else {
                out.files.insert(rel.clone(), e.path());
            }
            out.lower.insert(rel.to_lowercase(), rel);
        }
    }
    Ok(out)
}

/// A file here, read for a comparison.
enum Here {
    Bytes(Vec<u8>),
    /// Not read: acm does not read it (a `.env`, a credential file).
    Denied,
    TooLarge,
}

fn read_here(paths: &Paths, fs: &SafeFs, p: &Path) -> Result<Here, UpdateError> {
    match fs.read_all(p, engine::MAX_FILE_BYTES) {
        Ok(b) => Ok(Here::Bytes(b)),
        Err(ReadError::Denied) => Ok(Here::Denied),
        Err(ReadError::TooLarge) => Ok(Here::TooLarge),
        Err(ReadError::NotFound) => Err(UpdateError::Write(WriteError::Stale(
            Display::new(paths.home()).path(p),
        ))),
        Err(ReadError::Io(_)) => Err(UpdateError::Write(WriteError::Io(
            text::common::read_failed(&Display::new(paths.home()).path(p)),
        ))),
    }
}

/// `true` when `bytes` are the blob `id`, as they are or with Windows line
/// endings read as `\n`.
fn same_blob(bytes: &[u8], id: &Oid) -> bool {
    gitobj::blob_id(bytes) == *id || gitobj::blob_id_lf(bytes).is_some_and(|x| x == *id)
}

// ---- fetching ----------------------------------------------------------------------

/// A file list asked through the cache: the answer, and whether the
/// network was used.
enum TreeFail {
    Fetch(FetchError),
    Shape,
}

async fn get_tree<F: Fetch>(
    ctx: &CheckCtx<'_>,
    fetcher: &F,
    url: &str,
    max_age: Duration,
    asked: &mut u32,
) -> Result<TreeList, TreeFail> {
    let cache = Cache::new(ctx.paths.cache_dir());
    let c = cache
        .fetch_within(
            fetcher,
            SourceId::SkillRepos.slug(),
            url,
            ctx.now,
            max_age,
            false,
        )
        .await
        .map_err(TreeFail::Fetch)?;
    match c.got {
        Got::Stale => return Err(TreeFail::Fetch(c.error.unwrap_or(FetchError::Network))),
        Got::Network => *asked += 1,
        Got::Cache => {}
    }
    parse_tree(&c.body).map_err(|_| TreeFail::Shape)
}

/// Saves that GitHub may not be asked before `until`, for the next checks
/// and plans.
fn save_limit(paths: &Paths, until: SystemTime) {
    let mut store = Store::load(paths);
    store.github.rate_limited_until = iso8601(until);
    if let Err(e) = store.save(paths) {
        log::warn!("回数の上限の時刻を保存できませんでした: {e}");
    }
}

/// What a failed request of a plan asked for.
#[derive(Debug, Clone, Copy)]
enum Asked<'a> {
    /// A file list.
    List,
    /// The file of this name (relative to the skill folder).
    File(&'a str),
}

/// A failed request of a plan, as its error.
fn plan_failure(ctx: &CheckCtx<'_>, e: FetchError, asked: Asked<'_>) -> UpdateError {
    if let Some(until) = e.retry_at(ctx.now) {
        save_limit(ctx.paths, until);
        return UpdateError::RateLimited {
            until: iso8601(until),
        };
    }
    match (e, asked) {
        (FetchError::NotFound, Asked::List) => UpdateError::Write(WriteError::Refused {
            code: "not_found",
            reason: crate::text!(
                "取得元のリポジトリが GitHub に見つかりません(非公開か、削除された可能性があります)",
                "The source repository was not found on GitHub (it may be private or deleted)"
            ),
        }),
        (FetchError::TooLarge, _) => UpdateError::refused(
            UpdateCode::TooLarge,
            crate::text!(
                "GitHub の応答が大きすぎるため、acm では更新できません",
                "acm cannot update it because GitHub’s answer is too large"
            ),
        ),
        (e, Asked::List) => {
            let why = e.text();
            UpdateError::refused(
                UpdateCode::FetchFailed,
                crate::text!(
                    "GitHub からファイルの一覧を取得できませんでした({why})",
                    "acm could not get the file list from GitHub ({why})",
                    why = why,
                ),
            )
        }
        (e, Asked::File(rel)) => {
            let (name, why) = (shown_name(rel), e.text());
            UpdateError::refused(
                UpdateCode::FetchFailed,
                crate::text!(
                    "GitHub から「{name}」を取得できませんでした({why})",
                    "acm could not get “{name}” from GitHub ({why})",
                    name = name,
                    why = why,
                ),
            )
        }
    }
}

fn tree_failure(ctx: &CheckCtx<'_>, e: TreeFail) -> UpdateError {
    match e {
        TreeFail::Fetch(e) => plan_failure(ctx, e, Asked::List),
        TreeFail::Shape => UpdateError::refused(UpdateCode::FetchFailed, shape()),
    }
}

/// GETs `urls` (at most [`FETCH_AT_ONCE`] at a time), answers in order.
async fn fetch_all<F: Fetch>(fetcher: &F, urls: &[String]) -> Vec<Result<Vec<u8>, FetchError>> {
    let mut out = Vec::with_capacity(urls.len());
    for chunk in urls.chunks(FETCH_AT_ONCE) {
        let get = |i: usize| {
            let url = chunk.get(i).cloned();
            async move {
                let url = url?;
                Some(match fetcher.get(FetchRequest::new(url)).await {
                    Ok(FetchOutcome::Fresh { body, .. }) => Ok(body),
                    // Nothing conditional was asked.
                    Ok(FetchOutcome::NotModified) => Err(FetchError::Network),
                    Err(e) => Err(e),
                })
            }
        };
        let (a, b, c, d) = tokio::join!(get(0), get(1), get(2), get(3));
        out.extend([a, b, c, d].into_iter().flatten());
    }
    out
}

// ---- the plan ----------------------------------------------------------------------------

/// A file the update writes.
struct Put {
    rel: String,
    abs: PathBuf,
    before: Snap,
    blob: Blob,
    /// The file here was changed (it is neither the installed version nor
    /// the new one).
    changed_here: bool,
}

/// `YYYY-MM-DDTHH:MM:SS.sssZ` (UTC), the form of `Date.toISOString`.
fn iso_millis(t: SystemTime) -> String {
    let base = iso8601(t).unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
    let ms = t
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_millis());
    format!("{}.{ms:03}Z", base.trim_end_matches('Z'))
}

/// A time written by [`iso8601`] or [`iso_millis`], read back.
pub fn parse_iso(s: &str) -> Option<SystemTime> {
    let s = s.strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.splitn(3, '-');
    let (y, m, day): (i64, i64, i64) = (
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
    );
    let time = time.split('.').next()?;
    let mut t = time.splitn(3, ':');
    let (h, mi, se): (i64, i64, i64) = (
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    // Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3_600 + mi * 60 + se;
    u64::try_from(secs)
        .ok()
        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// The lock file as it is now, and its entry for this skill.
struct LockNow {
    bytes: Vec<u8>,
    text: String,
    value: Value,
    entry: Value,
}

fn read_lock(paths: &Paths, fs: &SafeFs, f: &LockFacts) -> Result<LockNow, UpdateError> {
    let shown = Display::new(paths.home()).path(&f.file);
    engine::check_path(paths, fs, &f.file, false)?;
    let bytes = match engine::snap_of(paths, fs, &f.file)? {
        Snap::File(b) => b,
        _ => return Err(UpdateError::Write(WriteError::Stale(shown))),
    };
    let not_strict = || {
        UpdateError::Write(WriteError::Parse(
            shown.clone(),
            crate::text!(
                "厳密な JSON として読めないため、書き換えません",
                "it is not strict JSON, so acm does not rewrite it"
            ),
        ))
    };
    let text = String::from_utf8(bytes.clone()).map_err(|_| not_strict())?;
    let value: Value = serde_json::from_str(&text).map_err(|_| not_strict())?;
    let skills = value.get("skills").and_then(Value::as_object);
    let same_case = skills.map_or(0, |m| {
        m.keys()
            .filter(|k| k.to_lowercase() == f.key.to_lowercase())
            .count()
    });
    if same_case > 1 {
        let key = f.key.as_str();
        return Err(UpdateError::not_updatable(crate::text!(
            "ロックファイルに、大文字と小文字だけが違う「{key}」の記録が 2 つ以上あるため、acm では更新できません",
            "acm cannot update it because the lock file has records of “{key}” that differ only in case",
            key = key,
        )));
    }
    let Some(entry) = skills.and_then(|m| m.get(&f.key)).filter(|e| e.is_object()) else {
        return Err(UpdateError::Write(WriteError::Stale(shown)));
    };
    // The scan the plan comes from must still be the file's.
    let hash = entry.get("skillFolderHash").and_then(Value::as_str);
    if hash != f.skill_folder_hash.as_deref() {
        return Err(UpdateError::Write(WriteError::Stale(shown)));
    }
    Ok(LockNow {
        entry: entry.clone(),
        bytes,
        text,
        value,
    })
}

/// The lock file with `skills.<key>`'s `skillFolderHash` and `updatedAt`
/// set and its `commit` removed, edited in place: the new text, and the
/// key before the removed `commit`.
fn edit_lock(
    paths: &Paths,
    f: &LockFacts,
    lock: &LockNow,
    new_hash: &str,
    updated_at: &str,
) -> Result<(String, Option<Option<String>>), UpdateError> {
    let shown = Display::new(paths.home()).path(&f.file);
    let edit_failed = |why: Text| {
        UpdateError::Write(WriteError::Unsupported(crate::text!(
            "ロックファイル {p} をその場で書き換えられません({why})",
            "acm cannot edit the lock file {p} in place ({why})",
            p = shown,
            why = why,
        )))
    };
    let at = [Seg::key("skills"), Seg::key(f.key.as_str())];
    let mut w = JsonWork::parse(&lock.text).map_err(|e| edit_failed(e.text()))?;
    w.set(&at, "skillFolderHash", Value::String(new_hash.to_string()))
        .map_err(|e| edit_failed(e.text()))?;
    w.set(&at, "updatedAt", Value::String(updated_at.to_string()))
        .map_err(|e| edit_failed(e.text()))?;
    let removed = if lock.entry.get("commit").is_some() {
        let r = w.remove(&at, "commit").map_err(|e| edit_failed(e.text()))?;
        Some(r.and_then(|r| r.prev_key))
    } else {
        None
    };
    // Strict JSON after the edit, and nothing else changed (order kept).
    w.check(true).map_err(|e| edit_failed(e.text()))?;
    let strip = |v: &Value| {
        let mut v = v.clone();
        if let Some(e) = v
            .get_mut("skills")
            .and_then(|s| s.get_mut(f.key.as_str()))
            .and_then(Value::as_object_mut)
        {
            for k in ["skillFolderHash", "updatedAt", "commit"] {
                e.shift_remove(k);
            }
        }
        v
    };
    if !ordered_eq(&strip(&lock.value), &strip(w.value())) {
        return Err(edit_failed(crate::text!(
            "3 つの値のほかも変わってしまいます",
            "more than its three values would change"
        )));
    }
    Ok((w.text().to_string(), removed))
}

/// Harnesses that keep a copy of the skill of their own (the skills tool
/// copies when it cannot link, without writing `installMode`): this update
/// does not reach them.
fn copies(paths: &Paths, f: &LockFacts) -> Vec<(HarnessId, PathBuf)> {
    if f.install_mode.is_some() {
        return Vec::new();
    }
    let Some(name) = f.folder.file_name() else {
        return Vec::new();
    };
    [
        (HarnessId::Claude, paths.claude_skills()),
        (HarnessId::Copilot, paths.copilot_skills()),
        (HarnessId::Codex, paths.codex_skills()),
    ]
    .into_iter()
    .map(|(h, d)| (h, d.join(name)))
    .filter(|(_, p)| {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
    })
    .collect()
}

/// The host of a base URL, for the screen.
fn host_of(base: &str) -> String {
    url::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default()
}

/// A plan that updates the lock-file skill `asset` (see the module docs
/// for the steps). Uses the network before anything is approved; writes
/// nothing but the cache (and the time of a rate limit).
pub async fn plan<F: Fetch>(
    ctx: &CheckCtx<'_>,
    fetcher: Option<&F>,
    _scan: &AssetsResponse,
    asset: &Asset,
) -> Result<Plan, UpdateError> {
    let paths = ctx.paths;
    let display = Display::new(paths.home());
    let shown = |p: &Path| display.path(p);

    // 1. The lock entry, the conditions, the canonical folder.
    let Some(facts) = asset.upd.lock.as_ref() else {
        return Err(UpdateError::not_updatable(crate::text!(
            "ロックファイルに記録が無いため、acm では更新できません",
            "acm cannot update it because the lock file has no record of it"
        )));
    };
    let src = source_of(facts).map_err(UpdateError::not_updatable)?;
    if let Some(why) = apply_refusal(paths, facts) {
        return Err(UpdateError::not_updatable(why));
    }
    let fs = SafeFs::new(paths);
    let root = facts.folder.clone();
    engine::check_path(paths, &fs, &root, false)?;
    if !root.is_dir() {
        let p = shown(&root);
        return Err(unsupported(crate::text!(
            "{p} はフォルダーではありません",
            "{p} is not a folder",
            p = p,
        )));
    }
    let store = Store::load(paths);
    if let Some(until) = rate_limited_until(&store, ctx.now) {
        return Err(UpdateError::RateLimited {
            until: iso8601(until),
        });
    }
    let Some(fetcher) = fetcher else {
        return Err(UpdateError::refused(
            UpdateCode::FetchFailed,
            crate::text!(
                "通信しない設定のため、GitHub に問い合わせられません",
                "acm cannot ask GitHub because the network is not used here"
            ),
        ));
    };
    let lock = read_lock(paths, &fs, facts)?;
    let old_hash = facts
        .skill_folder_hash
        .clone()
        .unwrap_or_default()
        .to_ascii_lowercase();

    // 2. The source's list now.
    let mut api_asked = 0u32;
    let repo = src.repo_slug();
    let list = get_tree(
        ctx,
        fetcher,
        &tree_url(ctx.github, &repo, src.ref_or_head()),
        REUSE,
        &mut api_asked,
    )
    .await
    .map_err(|e| tree_failure(ctx, e))?;
    if list.truncated {
        return Err(UpdateError::refused(
            UpdateCode::TooLarge,
            crate::text!(
                "取得元のファイルが多すぎて GitHub が一覧の一部しか返さないため、acm では更新できません",
                "acm cannot update it because the source has so many files that GitHub returns only part of the list"
            ),
        ));
    }
    let Some(new_hash) = folder_sha(&list, &src.folder).map(str::to_string) else {
        let folder = src.folder.as_str();
        return Err(UpdateError::refused(
            UpdateCode::FolderMissing,
            crate::text!(
                "取得元に、この skill のフォルダー({folder})が見つかりません",
                "The folder of this skill ({folder}) was not found in the source",
                folder = folder,
            ),
        ));
    };
    if new_hash == old_hash {
        return Err(UpdateError::not_updatable(crate::text!(
            "すでに最新です",
            "It is already up to date"
        )));
    }
    let new = verify_folder(&inside_folder(&list, &src.folder), &new_hash)?;
    for rel in new.files.keys().chain(new.dirs.iter()) {
        let name = shown_name(rel);
        if rel.split('/').count() > MAX_DEPTH {
            return Err(unsupported(crate::text!(
                "取得元の「{name}」はフォルダーの深さが {max} 段を超えるため、acm では更新できません",
                "acm cannot update it because “{name}” in the source is more than {max} levels deep",
                name = name,
                max = MAX_DEPTH,
            )));
        }
        if rel.chars().count() > MAX_PATH_CHARS {
            return Err(unsupported(crate::text!(
                "取得元の「{name}」はパスが {max} 文字を超えるため、acm では更新できません",
                "acm cannot update it because the path of “{name}” in the source is longer than {max} characters",
                name = name,
                max = MAX_PATH_CHARS,
            )));
        }
    }

    // 3. The list of the installed version (by its tree sha: it does not
    // change, so a copy is used for good). Gone when the history was
    // rewritten: nothing is removed then, and changes here cannot be told.
    let mut cautions: Vec<Text> = vec![crate::text!(
        "skills CLI を同時に動かさないでください",
        "Do not run the skills CLI at the same time"
    )];
    let old = match get_tree(
        ctx,
        fetcher,
        &tree_url(ctx.github, &repo, &old_hash),
        FOREVER,
        &mut api_asked,
    )
    .await
    {
        Ok(l) if l.truncated => {
            return Err(UpdateError::refused(
                UpdateCode::TooLarge,
                crate::text!(
                    "手元の版のファイルが多すぎて GitHub が一覧の一部しか返さないため、acm では更新できません",
                    "acm cannot update it because the installed version has so many files that GitHub returns only part of its list"
                ),
            ));
        }
        Ok(l) => {
            if l.sha != old_hash {
                return Err(UpdateError::refused(UpdateCode::NotUpdatable, shape()));
            }
            Some(verify_folder(&l.items, &old_hash)?)
        }
        Err(TreeFail::Fetch(FetchError::NotFound)) => {
            cautions.push(crate::text!(
                "手元の版のファイル一覧を取得元から得られないため、手元で変えたファイルを見分けられず、取得元で消えたファイルも残します",
                "acm cannot get the file list of the installed version from the source, so it cannot tell which files were changed here, and it keeps the files the source removed"
            ));
            None
        }
        Err(e) => return Err(tree_failure(ctx, e)),
    };
    // A name whose case alone changes.
    if let Some(old) = &old {
        let before = old.lower();
        for p in new.files.keys().chain(new.dirs.iter()) {
            if let Some(q) = before.get(&p.to_lowercase()).filter(|q| **q != p.as_str()) {
                return Err(unsupported(crate::text!(
                    "新しい版で「{a}」が「{b}」に、大文字と小文字だけ変わるため、acm では更新できません",
                    "acm cannot update it because the new version changes “{a}” to “{b}” in case only",
                    a = shown_name(q),
                    b = shown_name(p),
                )));
            }
        }
    }

    // 6. What is here, against both lists.
    let here = walk(paths, &root)?;
    let mut writes: Vec<Put> = Vec::new();
    let mut deletes: Vec<(String, PathBuf, Vec<u8>)> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for (rel, nb) in &new.files {
        if excluded(rel) {
            continue;
        }
        let was = old.as_ref().and_then(|o| o.files.get(rel));
        if was.is_some_and(|w| w.id == nb.id) {
            // Unchanged in the source: what is here stays as it is.
            continue;
        }
        let abs = names::join_checked(&root, rel).map_err(|bad| unsupported(bad.text(rel)))?;
        if is_env(rel) {
            return Err(UpdateError::Write(WriteError::Denied(shown(&abs))));
        }
        let name = shown_name(rel);
        for a in ancestors(rel).chain(std::iter::once(rel.as_str())) {
            if here.links.contains(a) {
                let a = shown_name(a);
                return Err(UpdateError::Write(WriteError::Link(crate::text!(
                    "手元の「{a}」はリンクのため、書き換えません",
                    "acm does not rewrite “{a}” here because it is a link",
                    a = a,
                ))));
            }
            if let Some(q) = here
                .lower
                .get(&a.to_lowercase())
                .filter(|q| q.as_str() != a)
            {
                return Err(unsupported(crate::text!(
                    "手元の「{a}」と取得元の「{b}」は大文字と小文字だけが違うため、acm では更新できません",
                    "acm cannot update it because “{a}” here and “{b}” in the source differ only in case",
                    a = shown_name(q),
                    b = shown_name(a),
                )));
            }
        }
        if let Some(a) = ancestors(rel).find(|a| here.files.contains_key(*a)) {
            let a = shown_name(a);
            return Err(unsupported(crate::text!(
                "手元の「{a}」はファイルのため、取得元のフォルダーを作れません",
                "“{a}” here is a file, so acm cannot make the folder from the source",
                a = a,
            )));
        }
        if here.dirs.contains(rel) {
            return Err(unsupported(crate::text!(
                "手元の「{name}」はフォルダーのため、取得元のファイルで置き換えられません",
                "“{name}” here is a folder, so acm cannot replace it with the file from the source",
                name = name,
            )));
        }
        let (before, changed_here) = match here.files.get(rel) {
            None => (Snap::Absent, false),
            Some(p) => match read_here(paths, &fs, p)? {
                Here::Bytes(b) => {
                    if same_blob(&b, &nb.id) {
                        continue;
                    }
                    // Not the installed version (or a file of the person's
                    // where the source adds one): changed here.
                    let changed = old.is_some() && !was.is_some_and(|w| same_blob(&b, &w.id));
                    (Snap::File(b), changed)
                }
                Here::Denied => return Err(UpdateError::Write(WriteError::Denied(shown(p)))),
                Here::TooLarge => {
                    return Err(UpdateError::refused(
                        UpdateCode::TooLarge,
                        crate::text!(
                            "手元の「{name}」が大きすぎるため、acm では更新できません",
                            "acm cannot update it because “{name}” here is too large",
                            name = name,
                        ),
                    ));
                }
            },
        };
        writes.push(Put {
            rel: rel.clone(),
            abs,
            before,
            blob: nb.clone(),
            changed_here,
        });
    }
    if let Some(old) = &old {
        for (rel, ob) in &old.files {
            if new.files.contains_key(rel) || excluded(rel) {
                continue;
            }
            let Some(p) = here.files.get(rel) else {
                continue;
            };
            if is_env(rel) {
                kept.push(rel.clone());
                continue;
            }
            match read_here(paths, &fs, p)? {
                Here::Bytes(b) if same_blob(&b, &ob.id) => {
                    let abs = names::join_checked(&root, rel)
                        .map_err(|bad| unsupported(bad.text(rel)))?;
                    deletes.push((rel.clone(), abs, b));
                }
                _ => kept.push(rel.clone()),
            }
        }
    }
    for rel in here.files.keys() {
        let known =
            new.files.contains_key(rel) || old.as_ref().is_some_and(|o| o.files.contains_key(rel));
        if !known && !excluded(rel) {
            kept.push(rel.clone());
        }
    }
    kept.sort();
    kept.dedup();

    // 4. The limits, before anything is fetched.
    let changed = writes.len() + deletes.len();
    if changed > MAX_CHANGED_FILES {
        return Err(UpdateError::refused(
            UpdateCode::TooLarge,
            crate::text!(
                "変わるファイルが {n} 件あり、acm が 1 回で更新できる {max} 件を超えます",
                "{n} files would change, more than the {max} acm updates at once",
                n = changed,
                max = MAX_CHANGED_FILES,
            ),
        ));
    }
    let mib = MAX_HELD_BYTES / (1024 * 1024);
    let held_bytes_over = || {
        UpdateError::refused(
            UpdateCode::TooLarge,
            crate::text!(
                "変わるファイルが合わせて {max} MiB を超えるため、acm では更新できません",
                "acm cannot update it because the files that change come to more than {max} MiB",
                max = mib,
            ),
        )
    };
    let mut held = 0usize;
    for w in &writes {
        let size = usize::try_from(w.blob.size.unwrap_or(0)).unwrap_or(usize::MAX);
        if size > MAX_FILE_BYTES {
            let name = shown_name(&w.rel);
            let max = MAX_FILE_BYTES / (1024 * 1024);
            return Err(UpdateError::refused(
                UpdateCode::TooLarge,
                crate::text!(
                    "取得元の「{name}」が大きすぎるため({max} MB まで)、acm では更新できません",
                    "acm cannot update it because “{name}” in the source is too large (up to {max} MB)",
                    name = name,
                    max = max,
                ),
            ));
        }
        held = held
            .saturating_add(size)
            .saturating_add(w.before.bytes().map_or(0, <[u8]>::len));
    }
    held = deletes
        .iter()
        .fold(held, |n, d| n.saturating_add(d.2.len()));
    if held > MAX_HELD_BYTES {
        return Err(held_bytes_over());
    }

    // 7. The files that change, pinned to the commit; once more by the ref
    // when one does not match its blob sha.
    let urls: Vec<String> = writes
        .iter()
        .map(|w| raw_url(ctx.github, &src, &list.sha, &w.rel).unwrap_or_default())
        .collect();
    let mut raw_asked = u32::try_from(urls.len()).unwrap_or(u32::MAX);
    let mut got: Vec<Option<Vec<u8>>> = Vec::with_capacity(writes.len());
    let mut again: Vec<usize> = Vec::new();
    for (i, r) in fetch_all(fetcher, &urls).await.into_iter().enumerate() {
        match r {
            Ok(b) if gitobj::blob_id(&b) == writes[i].blob.id => got.push(Some(b)),
            Ok(_) | Err(FetchError::NotFound) => {
                got.push(None);
                again.push(i);
            }
            Err(e) => return Err(plan_failure(ctx, e, Asked::File(&writes[i].rel))),
        }
    }
    if !again.is_empty() {
        let urls: Vec<String> = again
            .iter()
            .map(|&i| {
                raw_url(ctx.github, &src, src.ref_or_head(), &writes[i].rel).unwrap_or_default()
            })
            .collect();
        raw_asked = raw_asked.saturating_add(u32::try_from(urls.len()).unwrap_or(u32::MAX));
        for (k, r) in fetch_all(fetcher, &urls).await.into_iter().enumerate() {
            let i = again[k];
            match r {
                Ok(b) if gitobj::blob_id(&b) == writes[i].blob.id => got[i] = Some(b),
                Ok(_) | Err(FetchError::NotFound) => {
                    let name = shown_name(&writes[i].rel);
                    return Err(UpdateError::Refused {
                        code: UpdateCode::UpstreamChanged,
                        lines: vec![crate::text!(
                            "取得の間に上流が変わりました",
                            "The source changed while acm was fetching it"
                        )],
                        paths: vec![name],
                    });
                }
                Err(e) => return Err(plan_failure(ctx, e, Asked::File(&writes[i].rel))),
            }
        }
    }
    let mut after: Vec<Vec<u8>> = Vec::with_capacity(writes.len());
    for (w, b) in writes.iter().zip(got) {
        let b = b.unwrap_or_default();
        if b.starts_with(LFS_POINTER) {
            let name = shown_name(&w.rel);
            return Err(unsupported(crate::text!(
                "取得元の「{name}」は Git LFS のポインターのため、acm では更新できません",
                "acm cannot update it because “{name}” in the source is a Git LFS pointer",
                name = name,
            )));
        }
        after.push(b);
    }

    // 8. The new SKILL.md keeps its name (switching a skill off works by
    // its name) and has a description.
    let skill_file = src.skill_file.as_str();
    if !new.files.contains_key(skill_file) {
        return Err(UpdateError::not_updatable(crate::text!(
            "取得元の新しい版に {file} がありません",
            "The new version in the source has no {file}",
            file = skill_file,
        )));
    }
    if let Some(i) = writes.iter().position(|w| w.rel == skill_file) {
        let fm = match frontmatter::parse(&String::from_utf8_lossy(&after[i])) {
            Parsed::Ok(f) | Parsed::Invalid(f) => f,
            Parsed::Missing => Default::default(),
        };
        let (Some(new_name), Some(_)) = (
            fm.name.as_deref().map(str::trim).filter(|n| !n.is_empty()),
            fm.description
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty()),
        ) else {
            return Err(UpdateError::not_updatable(crate::text!(
                "取得元の新しい {file} に name と description がそろっていないため、acm では更新できません",
                "acm cannot update it because the new {file} in the source lacks a name or a description",
                file = skill_file,
            )));
        };
        let current = here
            .files
            .get(skill_file)
            .and_then(|p| fs.read_all(p, engine::MAX_FILE_BYTES).ok())
            .and_then(|b| match frontmatter::parse(&String::from_utf8_lossy(&b)) {
                Parsed::Ok(f) | Parsed::Invalid(f) => f.name,
                Parsed::Missing => None,
            })
            .unwrap_or_else(|| asset.name.clone());
        if new_name != current.trim() {
            return Err(UpdateError::not_updatable(crate::text!(
                "新しい版では skill の名前が「{old}」から「{new}」に変わるため、acm では更新できません(無効の印が名前で効くため)",
                "acm cannot update it because the new version renames the skill from “{old}” to “{new}” (switching it off works by its name)",
                old = shown_name(&current),
                new = shown_name(new_name),
            )));
        }
    }

    // 9. The changes: the files written, those removed, the lock file last.
    let mut changes: Vec<Change> = Vec::new();
    let mut overwritten: Vec<String> = Vec::new();
    let mut executables: Vec<String> = Vec::new();
    let mut created: BTreeSet<String> = BTreeSet::new();
    for (w, bytes) in writes.into_iter().zip(after) {
        if w.changed_here {
            overwritten.push(w.rel.clone());
        }
        if runnable(&w.rel, w.blob.mode) {
            executables.push(w.rel.clone());
        }
        if matches!(w.before, Snap::Absent) {
            created.extend(
                ancestors(&w.rel)
                    .filter(|a| !here.dirs.contains(*a))
                    .map(str::to_string),
            );
        }
        let warning = w.changed_here.then(|| {
            crate::text!(
                "手元で書き換えたファイルを上書きします(バックアップから戻せます)",
                "acm overwrites a file that was changed here (the backup can restore it)"
            )
        });
        changes.push(Change {
            path: w.abs,
            before: w.before,
            after: Snap::File(bytes),
            format: Format::Raw,
            role: Role::File,
            summary: None,
            warning,
        });
    }
    for (_, abs, bytes) in deletes {
        changes.push(Change {
            path: abs,
            before: Snap::File(bytes),
            after: Snap::Absent,
            format: Format::Raw,
            role: Role::File,
            summary: None,
            warning: None,
        });
    }
    // Every file stays inside the folder (part by part), with no link on
    // the way and nothing acm never writes; the engine looks again right
    // before it writes.
    for c in &changes {
        if !names::inside(&root, &c.path) {
            let p = shown(&c.path);
            return Err(unsupported(crate::text!(
                "{p} は書き換えるフォルダーの外にあるため、書き込みません",
                "acm does not write {p} because it is outside the folder it rewrites",
                p = p,
            )));
        }
        engine::check_path(paths, &fs, &c.path, false)?;
    }
    let updated_at = iso_millis(ctx.now);
    let (lock_text, removed) = edit_lock(paths, facts, &lock, &new_hash, &updated_at)?;
    changes.push(Change {
        path: facts.file.clone(),
        before: Snap::File(lock.bytes.clone()),
        after: Snap::File(lock_text.into_bytes()),
        format: Format::Json,
        role: Role::Config,
        summary: None,
        warning: None,
    });

    for (h, p) in copies(paths, facts) {
        let p = shown(&p);
        cautions.push(crate::text!(
            "{p} は {harness} 用の写しのため、この更新では変わりません",
            "{p} is a copy for {harness}, so this update does not change it",
            p = p,
            harness = h,
        ));
    }
    let mut created_dirs: Vec<String> = created.into_iter().collect();
    created_dirs.sort_by_key(|d| d.matches('/').count());
    let created_dirs: Vec<PathBuf> = created_dirs
        .iter()
        .filter_map(|d| names::join_checked(&root, d).ok())
        .collect();
    let mut readers: Vec<HarnessId> = asset.readers.iter().map(|r| r.harness).collect();
    readers.sort();
    readers.dedup();
    let mut network = Vec::new();
    if api_asked > 0 {
        network.push(NetworkUse {
            host: host_of(&ctx.github.api),
            what: crate::text!(
                "取得元と手元の版のファイル一覧",
                "The file lists of the source and of the installed version"
            ),
            count: Some(api_asked),
        });
    }
    if raw_asked > 0 {
        network.push(NetworkUse {
            host: host_of(&ctx.github.raw),
            what: crate::text!(
                "変わったファイル(コミットに固定し、中身を一覧と照合します)",
                "The files that changed (pinned to the commit, each checked against the list)"
            ),
            count: Some(raw_asked),
        });
    }
    let from = gitobj::short(&old_hash);
    let to = gitobj::short(&new_hash);
    let subject = UpdateSubject {
        asset_name: asset.name.clone(),
        method: UpdateMethod::SkillLock,
        from: from.clone(),
        to: to.clone(),
        origin: repo.clone(),
        lock: Some(LockUndo {
            file: facts.file.clone(),
            key: facts.key.clone(),
            skill_folder_hash: facts.skill_folder_hash.clone().unwrap_or_default(),
            updated_at: lock
                .entry
                .get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_string),
            commit: lock
                .entry
                .get("commit")
                .and_then(Value::as_str)
                .map(str::to_string),
            commit_after: removed.flatten(),
            entry: serde_json::to_string(&lock.entry).ok(),
        }),
        git: None,
        created_dirs,
        dir_roots: vec![root.clone()],
        assets: vec![asset.id.clone()],
    };
    let info = UpdatePlanInfo {
        method: UpdateMethod::SkillLock,
        asset_id: asset.id.clone(),
        asset_name: asset.name.clone(),
        from,
        to,
        origin: repo,
        readers,
        restart: false,
        undo: UndoScope::Full,
        folder: Some(FolderInfo {
            root: root.clone(),
            kept,
            overwritten_local: overwritten,
            executables,
        }),
        commits: None,
        network,
        cautions,
        affected_assets: Vec::new(),
        other_files: None,
    };
    let plan = Plan::new(
        PlanKind::Update,
        subject.title(),
        Some(asset.id.clone()),
        None,
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject))
    .with_dir_roots(vec![root])
    .with_update(info);
    if plan.held_bytes() > MAX_HELD_BYTES {
        return Err(held_bytes_over());
    }
    log::info!(
        "ロックの skill の更新を計画しました({} → {}、{} 件のファイル)",
        gitobj::short(&old_hash),
        gitobj::short(&new_hash),
        changed
    );
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> LockFacts {
        LockFacts {
            file: PathBuf::from("C:/h/.agents/.skill-lock.json"),
            key: "pdf".into(),
            version: Some(3),
            source: Some("anthropics/skills".into()),
            source_type: Some("github".into()),
            source_url: Some("https://github.com/anthropics/skills.git".into()),
            skill_path: Some("skills/pdf/SKILL.md".into()),
            skill_folder_hash: Some("a".repeat(40)),
            folder: PathBuf::from("C:/h/.agents/skills/pdf"),
            ..LockFacts::default()
        }
    }

    #[test]
    fn a_lock_entry_names_its_source() {
        let s = source_of(&facts()).unwrap();
        assert_eq!(s.repo_slug(), "anthropics/skills");
        assert_eq!(s.folder, "skills/pdf");
        assert_eq!(s.skill_file, "SKILL.md");
        assert_eq!(s.record_key(), "anthropics/skills@HEAD");
        let mut f = facts();
        f.source = None;
        f.git_ref = Some("v1.2".into());
        let s = source_of(&f).unwrap();
        assert_eq!(s.repo_slug(), "anthropics/skills");
        assert_eq!(s.record_key(), "anthropics/skills@v1.2");
        f.skill_path = Some("skills/pdf/skill.md".into());
        assert_eq!(source_of(&f).unwrap().skill_file, "skill.md");
    }

    /// A change of the facts, and the part of the reason it gives.
    type Case = (fn(&mut LockFacts), &'static str);

    #[test]
    fn what_acm_does_not_check() {
        let cases: Vec<Case> = vec![
            (|f| f.version = Some(2), "not version 3"),
            (|f| f.source_type = None, "did not install it from GitHub"),
            (
                |f| f.source_type = Some("local".into()),
                "did not install it from GitHub",
            ),
            (|f| f.skill_folder_hash = Some("abc".into()), "hash"),
            (|f| f.skill_path = None, "does not say where"),
            (
                |f| f.skill_path = Some("SKILL.md".into()),
                "top of its repository",
            ),
            (
                |f| f.skill_path = Some("skills/pdf/README.md".into()),
                "not a SKILL.md",
            ),
            (
                |f| f.skill_path = Some("a/../b/SKILL.md".into()),
                "as a file name",
            ),
            (|f| f.git_ref = Some("feature/x".into()), "ref holds"),
            (|f| f.git_ref = Some("-x".into()), "ref holds"),
            (
                |f| {
                    f.source = Some("not a repo".into());
                    f.source_url = None;
                },
                "repository is not known",
            ),
        ];
        for (change, why) in cases {
            let mut f = facts();
            change(&mut f);
            let err = source_of(&f).expect_err(why);
            assert!(err.en().contains(why), "{why}: {}", err.en());
        }
    }

    #[test]
    fn file_lists_are_read_strictly() {
        let sha = "b".repeat(40);
        let body = format!(
            r#"{{"sha":"{sha}","truncated":false,"tree":[
                {{"path":"skills/pdf","mode":"040000","type":"tree","sha":"{sha}"}},
                {{"path":"skills/pdf/SKILL.md","mode":"100644","type":"blob","sha":"{sha}","size":5}}]}}"#
        );
        let l = parse_tree(&body).unwrap();
        assert_eq!(l.items.len(), 2);
        assert_eq!(l.items[1].size, Some(5));
        assert_eq!(folder_sha(&l, "skills/pdf"), Some(sha.as_str()));
        assert_eq!(folder_sha(&l, "skills/PDF"), None);
        assert_eq!(folder_sha(&l, "skills/pdf/SKILL.md"), None);
        assert!(parse_tree("{}").is_err());
        assert!(parse_tree(r#"{"sha":"x","tree":[]}"#).is_err());
        let no_mode =
            format!(r#"{{"sha":"{sha}","tree":[{{"path":"a","type":"blob","sha":"{sha}"}}]}}"#);
        assert!(parse_tree(&no_mode).is_err());
    }

    #[test]
    fn times_round_trip() {
        let t = UNIX_EPOCH + Duration::from_millis(1_764_412_345_678);
        let s = iso_millis(t);
        assert_eq!(s.len(), "2025-11-29T10:32:25.678Z".len());
        assert!(s.ends_with(".678Z"), "{s}");
        assert_eq!(
            parse_iso(&s),
            Some(UNIX_EPOCH + Duration::from_secs(1_764_412_345))
        );
        let plain = iso8601(t).unwrap();
        assert_eq!(parse_iso(&plain), parse_iso(&s));
        assert_eq!(
            parse_iso("2000-02-29T00:00:00Z"),
            Some(UNIX_EPOCH + Duration::from_secs(951_782_400))
        );
        assert_eq!(parse_iso("nope"), None);
        assert_eq!(parse_iso("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn excluded_names_are_exact() {
        assert!(excluded("metadata.json"));
        assert!(excluded("a/metadata.json"));
        assert!(!excluded("Metadata.json"));
        assert!(!excluded("metadata.json.bak"));
        assert!(excluded("__pycache__/x.pyc"));
        assert!(excluded("a/.git/config"));
        assert!(!excluded("a/.github/x.yml"));
        assert!(is_env(".env") && is_env("a/.ENV.local") && !is_env("a/env.md"));
        assert!(runnable("run.PS1", Mode::File) && runnable("x", Mode::Exec));
        assert!(!runnable("README.md", Mode::File));
        assert_eq!(ancestors("a/b/c").collect::<Vec<_>>(), ["a", "a/b"]);
    }

    #[test]
    fn urls() {
        let base = GithubBase::production();
        assert_eq!(
            tree_url(&base, "o/r", "HEAD"),
            "https://api.github.com/repos/o/r/git/trees/HEAD?recursive=1"
        );
        let src = source_of(&facts()).unwrap();
        assert_eq!(
            raw_url(&base, &src, "abc", "scripts/a b.py").as_deref(),
            Some(
                "https://raw.githubusercontent.com/anthropics/skills/abc/skills/pdf/scripts/a%20b.py"
            )
        );
    }
}
