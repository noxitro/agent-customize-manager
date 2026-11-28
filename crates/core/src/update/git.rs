//! Skills read through a link whose real folder is in a git working tree
//! (P5).
//!
//! A check ([`check`]) asks the remote with `git ls-remote` and writes
//! nothing, neither in the working tree nor in its `.git`. First git
//! itself, once (`git_missing`, `git_too_old` before [`MIN_VERSION`]); then
//! per working tree (once for all the skills in it, at most [`PARALLEL`]
//! trees at a time):
//!
//! 1. `rev-parse --show-toplevel --absolute-git-dir --is-shallow-repository`:
//!    the tree is the one the scan found (else `git_failed`), and not a
//!    shallow clone (`git_shallow`);
//! 2. `--no-optional-locks status --porcelain=v2 --branch -z
//!    --untracked-files=no --ignore-submodules=all`: `HEAD`, the branch
//!    (`git_detached` without one) and whether tracked files changed
//!    (`git_dirty`) or another git is running (`.git/index.lock`,
//!    `git_locked`); these two are kept with the result, since they stop
//!    the update only;
//! 3. `for-each-ref` of the branch: its upstream (`git_no_upstream`,
//!    `git_local_upstream` for one on this PC's branches);
//! 4. `ls-remote --get-url` (no network): the host shown and stored, never
//!    the address itself;
//! 5. `ls-remote --exit-code` of the upstream branch: its commit
//!    (`git_upstream_gone` when the branch is gone, `git_auth`,
//!    `fetch_failed`, `git_timeout`); a remote on this PC is read with
//!    `--upload-pack=git-upload-pack`, so its `remote.*.uploadpack` setting
//!    starts no program;
//! 6. `cat-file -e` and `rev-list --left-right --count`: behind (with the
//!    count when the commits are here already), ahead or diverged.
//!
//! Every command gets [`crate::cli::git_args`] (no hooks, no fsmonitor, no
//! prompt) and [`crate::paths::Paths::git_env`] for reading (no optional
//! locks), and runs only in a tree whose `.git` folder is right in its
//! toplevel, with that toplevel's parent as `GIT_CEILING_DIRECTORIES`: git
//! never looks for a repository above it (a home kept in git, the real
//! profile of a test). Output cut at the limit gives no result (`git_failed`), since
//! what was cut could change the answer. git's messages go to the log only
//! masked ([`mask_output`]: addresses without user, password or query, user
//! folders hidden); the records ([`super::state::GitRecord`]) hold codes,
//! commits and the host only.
//!
//! A record is laid over the list ([`view`]) only while the `HEAD` read
//! from the files of `.git` is still the one checked. A repository whose
//! references are kept as a reftable has no such fingerprint and is not
//! checked.
//!
//! A plan (stage 2) fetches the objects only (`--refmap=`, no ref written),
//! shows the commits and files that change and the settings that start
//! programs ([`disclosed_config`]), and runs one command:
//! `git merge --ff-only --no-overwrite-ignore <sha>`
//! ([`crate::write::engine::Expect::GitFastForward`]); its undo is
//! `git reset --keep <from>` ([`crate::write::engine::Expect::GitResetKeep`]).
//! Those parts are not here yet.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::cli::{self, ChildEnv, LaunchSpec, ResolveError, RunError, RunLimits, RunOutput};
use crate::model::{Asset, AssetsResponse, GitFacts, UpdateCode, UpdateState};
use crate::paths::{GitPhase, Paths};
use crate::scan::mcp::mask_url;
use crate::scan::util::{iso8601, mask_user_dirs, strip_verbatim};
use crate::text::Text;
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::names;
use super::state::{GitRecord, Relation, Store};
use super::{CheckCtx, CheckPart, UpdateError, Verified};

/// The oldest git acm runs (`check-attr --source` of the plans).
pub const MIN_VERSION: (u32, u32) = (2, 40);

/// Working trees checked at the same time.
pub const PARALLEL: usize = 4;

/// The limits of the commands of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitLimits {
    /// Time of the commands that read this PC only.
    pub local: Duration,
    /// Time of `ls-remote` (asks the remote).
    pub remote: Duration,
    /// Output kept of each stream of a command (`status` lists the changed
    /// files); a command that prints more gives no answer.
    pub output: usize,
}

impl Default for GitLimits {
    fn default() -> Self {
        GitLimits {
            local: Duration::from_secs(20),
            remote: Duration::from_secs(60),
            output: 1024 * 1024,
        }
    }
}

/// What [`precheck`] found before a git command, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitBefore {}

/// The key of a working tree in `updates.json` (and for grouping the
/// skills of one tree): its normalised toplevel.
pub fn record_key(toplevel: &Path) -> String {
    crate::safefs::normalize(toplevel)
}

/// The first 7 digits of a commit, as shown.
pub fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

// ---- the arguments ------------------------------------------------------------------

/// A remote's name acm passes to git: letters, digits and `._-`, not
/// starting with `-`.
pub fn valid_remote(r: &str) -> bool {
    !r.is_empty()
        && !r.starts_with('-')
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// A branch name acm passes to git: letters, digits and `._/-`, no `..`
/// or `//`, and no part that is empty or starts with `-`.
pub fn valid_branch(b: &str) -> bool {
    !b.is_empty()
        && !b.contains("..")
        && b.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c))
        && b.split('/').all(|p| !p.is_empty() && !p.starts_with('-'))
}

/// `refs/heads/<branch>` with a [`valid_branch`].
pub fn valid_remote_ref(r: &str) -> bool {
    r.strip_prefix("refs/heads/").is_some_and(valid_branch)
}

/// A full commit id: 40 (SHA-1) or 64 (SHA-256) lower-case hex digits.
pub fn valid_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `true` for a remote on this PC: `file://`, a drive (`C:\`, `C:/`), an
/// absolute or UNC path, or a relative one (git's own rule: no scheme and
/// no `host:` before the first `/`).
pub fn is_local_url(url: &str) -> bool {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("file://") {
        return true;
    }
    if lower.contains("://") {
        return false;
    }
    let b = u.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return true;
    }
    if u.starts_with(['/', '\\', '.']) {
        return true;
    }
    match (u.find(':'), u.find('/')) {
        (Some(c), Some(s)) => c > s,
        (Some(_), None) => false,
        _ => true,
    }
}

/// The host of a remote's address, without user, password, port or path
/// (`None` for a remote on this PC or an address acm cannot read).
pub fn remote_host(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() || is_local_url(u) {
        return None;
    }
    if u.contains("://") {
        let parsed = url::Url::parse(u).ok()?;
        return parsed.host_str().map(|h| h.to_ascii_lowercase());
    }
    // `[user@]host:path`
    let (before, _) = u.split_once(':')?;
    let host = before.rsplit('@').next()?;
    let ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._[]".contains(&b));
    ok.then(|| host.to_ascii_lowercase())
}

/// git's output for the log: on one line, cut short, every address masked
/// ([`mask_url`]: no user, password, query or fragment) and user folders
/// hidden. git's raw messages never go to the log, the records or the
/// screen.
pub fn mask_output(s: &str) -> String {
    const MAX: usize = 400;
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.contains("://") || (word.contains('@') && word.contains(':')) {
            out.push_str(&mask_url(word));
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in s.chars() {
        if c.is_whitespace() || matches!(c, '\'' | '"' | '`') {
            flush(&mut word, &mut out);
            out.push(if c == '\n' || c == '\r' { ' ' } else { c });
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    let out = mask_user_dirs(
        out.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .as_str(),
    );
    if out.chars().count() > MAX {
        let mut cut: String = out.chars().take(MAX).collect();
        cut.push('…');
        cut
    } else {
        out
    }
}

/// What git's (English, `LC_ALL=C`) error says, as a code.
pub fn classify(stderr: &str) -> UpdateCode {
    let s = stderr.to_ascii_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|n| s.contains(n));
    if any(&["dubious ownership"]) {
        UpdateCode::GitUnsafeDir
    } else if any(&["index.lock"]) {
        UpdateCode::GitLocked
    } else if any(&[
        "terminal prompts disabled",
        "could not read username",
        "could not read password",
        "unable to get password",
        "unable to get username",
        "authentication failed",
        "permission denied (publickey",
        "host key verification failed",
        "returned error: 401",
        "returned error: 403",
        "access denied",
    ]) {
        UpdateCode::GitAuth
    } else if any(&["operation too slow", "timed out"]) {
        UpdateCode::GitTimeout
    } else if any(&[
        "could not resolve host",
        "failed to connect",
        "couldn't connect",
        "connection refused",
        "unable to access",
        "could not read from remote repository",
        "does not appear to be a git repository",
        "the remote end hung up",
        "early eof",
        "repository not found",
        "not found",
        "ssl",
    ]) {
        UpdateCode::FetchFailed
    } else {
        UpdateCode::GitFailed
    }
}

/// `git version 2.53.0.windows.2` → `(2, 53)`.
pub fn parse_version(out: &str) -> Option<(u32, u32)> {
    let v = out.split_whitespace().nth(2)?;
    let mut parts = v.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

// ---- running git ---------------------------------------------------------------------

/// Why a git command gave no answer: the code, the step (a git command or
/// what was checked, for the log) and git's message (masked).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failed {
    code: UpdateCode,
    step: &'static str,
    output: String,
}

impl Failed {
    fn new(code: UpdateCode, step: &'static str) -> Self {
        Failed {
            code,
            step,
            output: String::new(),
        }
    }

    /// A command that ended with an error: its code from git's message.
    fn from_output(step: &'static str, out: &RunOutput) -> Self {
        Failed {
            code: classify(&out.stderr),
            step,
            output: format!("exit {:?}: {}", out.code, mask_output(&out.stderr)),
        }
    }
}

/// git, resolved once, run in one working tree.
struct Git<'a> {
    spec: &'a LaunchSpec,
    search: &'a cli::SearchEnv,
    env: &'a ChildEnv,
    top: &'a Path,
    /// Output kept of each stream ([`GitLimits::output`]).
    max: usize,
}

impl Git<'_> {
    /// Runs `git -C <top> <safe settings> <rest>`. Output cut at the limit
    /// is no answer.
    fn run(
        &self,
        step: &'static str,
        rest: &[&str],
        timeout: Duration,
    ) -> Result<RunOutput, Failed> {
        let args = cli::git_args(self.top, rest)
            .ok_or_else(|| Failed::new(UpdateCode::GitFailed, "path-not-unicode"))?;
        let limits = RunLimits {
            timeout,
            max_output: self.max,
            keep_tail: false,
        };
        match cli::run_spec("git", self.spec, &args, self.search, self.env, limits) {
            // What was cut could change the answer.
            Ok(out) if out.truncated => Err(Failed {
                code: UpdateCode::GitFailed,
                step,
                output: "output-cut".into(),
            }),
            Ok(out) => Ok(out),
            Err(RunError::Timeout(..)) => Err(Failed::new(UpdateCode::GitTimeout, step)),
            Err(e) => Err(Failed {
                code: UpdateCode::GitFailed,
                step,
                output: e.to_string(),
            }),
        }
    }

    /// [`Git::run`] that must end with exit code 0; its standard output.
    fn ok(&self, step: &'static str, rest: &[&str], timeout: Duration) -> Result<String, Failed> {
        let out = self.run(step, rest, timeout)?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(Failed::from_output(step, &out))
        }
    }
}

/// The parts of `status --porcelain=v2 --branch -z` a check uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Status {
    /// `HEAD` (`None` before the first commit).
    oid: Option<String>,
    /// The branch (`None` when `HEAD` is detached).
    branch: Option<String>,
    /// Tracked files with changes (staged, unstaged or in conflict).
    changed: Vec<String>,
}

fn parse_status(out: &str) -> Status {
    let mut st = Status::default();
    let mut records = out.split('\0');
    while let Some(r) = records.next() {
        if let Some(h) = r.strip_prefix("# ") {
            if let Some(v) = h.strip_prefix("branch.oid ") {
                st.oid = (v != "(initial)").then(|| v.to_string());
            } else if let Some(v) = h.strip_prefix("branch.head ") {
                st.branch = (v != "(detached)").then(|| v.to_string());
            }
        } else if r.starts_with("1 ") {
            st.changed
                .extend(r.splitn(9, ' ').nth(8).map(str::to_string));
        } else if r.starts_with("2 ") {
            st.changed
                .extend(r.splitn(10, ' ').nth(9).map(str::to_string));
            // The path it had before (a rename or a copy).
            records.next();
        } else if r.starts_with("u ") {
            st.changed
                .extend(r.splitn(11, ' ').nth(10).map(str::to_string));
        }
    }
    st
}

/// The commit of `remote_ref` in the output of `ls-remote`.
fn remote_commit(out: &str, remote_ref: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let (sha, name) = l.split_once('\t')?;
        (name.trim() == remote_ref && valid_sha(sha.trim())).then(|| sha.trim().to_string())
    })
}

/// Checks one working tree: its record, with the code of what stopped the
/// check when something did.
fn check_tree(git: &Git<'_>, facts: &GitFacts, limits: GitLimits, checked_at: &str) -> GitRecord {
    let mut rec = GitRecord {
        checked_at: checked_at.to_string(),
        head: facts.head.clone(),
        branch: facts.branch.clone(),
        ..GitRecord::default()
    };
    match read_tree(git, facts, limits, &mut rec) {
        Ok(()) => log::info!(
            "git の作業ツリー {} を確認しました({:?})",
            mask_user_dirs(&facts.toplevel.to_string_lossy()),
            rec.relation
        ),
        Err(f) => {
            log::info!(
                "git の作業ツリー {} を確認できませんでした({}、{}){}",
                mask_user_dirs(&facts.toplevel.to_string_lossy()),
                f.code.as_str(),
                f.step,
                if f.output.is_empty() {
                    String::new()
                } else {
                    format!(": {}", f.output)
                }
            );
            rec.error = Some(f.code.as_str().to_string());
            rec.relation = Relation::Unknown;
            rec.behind = None;
        }
    }
    rec
}

/// The steps of [`check_tree`] (see the module docs).
fn read_tree(
    git: &Git<'_>,
    facts: &GitFacts,
    limits: GitLimits,
    rec: &mut GitRecord,
) -> Result<(), Failed> {
    // 1. The tree is the one the scan found, with all its history.
    let out = git.ok(
        "rev-parse",
        &[
            "rev-parse",
            "--show-toplevel",
            "--absolute-git-dir",
            "--is-shallow-repository",
        ],
        limits.local,
    )?;
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let [top, git_dir, shallow, ..] = lines.as_slice() else {
        return Err(Failed::new(UpdateCode::GitFailed, "rev-parse-output"));
    };
    if !names::same(Path::new(top), &facts.toplevel)
        || !names::same(Path::new(git_dir), &facts.git_dir)
    {
        return Err(Failed::new(UpdateCode::GitFailed, "other-toplevel"));
    }
    if *shallow == "true" {
        return Err(Failed::new(UpdateCode::GitShallow, "shallow"));
    }

    // 2. HEAD, the branch and the tracked files (no index refresh).
    let out = git.run(
        "status",
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ],
        limits.local,
    )?;
    if out.code != Some(0) {
        return Err(Failed::from_output("status", &out));
    }
    let st = parse_status(&out.stdout);
    let Some(head) = st.oid.filter(|h| valid_sha(h)) else {
        return Err(Failed::new(UpdateCode::GitFailed, "no-commit"));
    };
    rec.head = Some(head.clone());
    rec.branch = st.branch.clone();
    let Some(branch) = st.branch else {
        return Err(Failed::new(UpdateCode::GitDetached, "detached"));
    };
    // What stands in the way of an update, kept with the result.
    let soft = if facts.git_dir.join("index.lock").exists() {
        Some(UpdateCode::GitLocked)
    } else if !st.changed.is_empty() {
        log::info!(
            "追跡しているファイルに未コミットの変更が {} 件あります",
            st.changed.len()
        );
        Some(UpdateCode::GitDirty)
    } else {
        None
    };
    if !valid_branch(&branch) {
        return Err(Failed::new(UpdateCode::GitFailed, "branch-name"));
    }

    // 3. Its upstream.
    let out = git.ok(
        "for-each-ref",
        &[
            "for-each-ref",
            "--format=%(upstream:remotename)%00%(upstream:remoteref)",
            &format!("refs/heads/{branch}"),
        ],
        limits.local,
    )?;
    let line = out.lines().next().unwrap_or("");
    let (remote, remote_ref) = line.split_once('\0').unwrap_or((line, ""));
    let (remote, remote_ref) = (remote.trim(), remote_ref.trim());
    if remote.is_empty() || remote_ref.is_empty() {
        return Err(Failed::new(UpdateCode::GitNoUpstream, "no-upstream"));
    }
    if remote == "." {
        return Err(Failed::new(UpdateCode::GitLocalUpstream, "local-upstream"));
    }
    if !valid_remote(remote) || !valid_remote_ref(remote_ref) {
        return Err(Failed::new(UpdateCode::GitFailed, "remote-name"));
    }
    rec.remote = Some(remote.to_string());

    // 4. Its address (not asked over the network): the host only is kept.
    let url = git.ok("get-url", &["ls-remote", "--get-url", remote], limits.local)?;
    let url = url.trim();
    rec.host = remote_host(url);

    // 5. The remote's commit of that branch.
    let mut args = vec!["ls-remote", "--exit-code"];
    if is_local_url(url) {
        args.push("--upload-pack=git-upload-pack");
    }
    args.extend([remote, remote_ref]);
    let out = git.run("ls-remote", &args, limits.remote)?;
    let remote_sha = match out.code {
        Some(0) => remote_commit(&out.stdout, remote_ref),
        Some(2) => None,
        _ => return Err(Failed::from_output("ls-remote", &out)),
    };
    let Some(remote_sha) = remote_sha else {
        return Err(Failed::new(UpdateCode::GitUpstreamGone, "ls-remote"));
    };
    rec.remote_sha = Some(remote_sha.clone());

    // 6. How HEAD and the remote's commit relate.
    if remote_sha == head {
        rec.relation = Relation::Same;
    } else {
        let probe = format!("{remote_sha}^{{commit}}");
        let here = git.run("cat-file", &["cat-file", "-e", &probe], limits.local)?;
        if here.code == Some(0) {
            let range = format!("HEAD...{remote_sha}");
            let out = git.ok(
                "rev-list",
                &["rev-list", "--left-right", "--count", &range],
                limits.local,
            )?;
            let mut n = out.split_whitespace().map(str::parse::<u32>);
            let (Some(Ok(ahead)), Some(Ok(behind))) = (n.next(), n.next()) else {
                return Err(Failed::new(UpdateCode::GitFailed, "rev-list-output"));
            };
            rec.relation = match (ahead, behind) {
                (0, 0) => Relation::Same,
                (0, _) => Relation::Behind,
                (_, 0) => Relation::Ahead,
                _ => Relation::Diverged,
            };
            rec.behind = (rec.relation == Relation::Behind).then_some(behind);
        } else {
            // Not fetched yet: newer (or diverged, which the plan finds
            // out); how many commits is known after fetching them.
            rec.relation = Relation::Behind;
        }
    }
    rec.error = soft.map(|c| c.as_str().to_string());
    Ok(())
}

/// Checks the working trees of `targets` (once per toplevel) and records
/// what it found in `store`. Runs git: blocking.
pub fn check(ctx: &CheckCtx<'_>, targets: &[&Asset], store: &mut Store, part: &mut CheckPart) {
    check_with(ctx, targets, store, part, GitLimits::default());
}

/// [`check`] with other limits (tests).
pub fn check_with(
    ctx: &CheckCtx<'_>,
    targets: &[&Asset],
    store: &mut Store,
    _part: &mut CheckPart,
    limits: GitLimits,
) {
    let ceilings = ctx.paths.git_search_ceilings();
    let mut trees: Vec<(String, &GitFacts)> = Vec::new();
    for a in targets {
        let Some(f) = a.upd.git.as_ref() else {
            continue;
        };
        let key = record_key(&f.toplevel);
        if trees.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if let Some(why) = unchecked_tree(f, &ceilings) {
            log::info!(
                "git の作業ツリー {} は確認しません: {}",
                mask_user_dirs(&f.toplevel.to_string_lossy()),
                match why {
                    Skip::NoHead => "HEAD をファイルから読めません",
                    Skip::Reftable => "参照が reftable の形で、HEAD の指紋を取れません",
                    Skip::NotDir => ".git がフォルダーではありません",
                    Skip::Home => "ホームフォルダーか、その上のフォルダーです",
                }
            );
            continue;
        }
        trees.push((key, f));
    }
    if trees.is_empty() {
        return;
    }
    let checked_at = iso8601(ctx.now).unwrap_or_default();
    let fail_all = |store: &mut Store, code: UpdateCode| {
        for (key, f) in &trees {
            store.git.insert(
                key.clone(),
                GitRecord {
                    checked_at: checked_at.clone(),
                    head: f.head.clone(),
                    branch: f.branch.clone(),
                    error: Some(code.as_str().to_string()),
                    ..GitRecord::default()
                },
            );
        }
    };
    let search = ctx.paths.cli_search();
    let spec = match cli::resolve_in("git", &search) {
        Ok(s) => s,
        Err(e) => {
            log::info!("git を起動できません: {e}");
            let code = match e {
                ResolveError::NotFound(_) => UpdateCode::GitMissing,
                _ => UpdateCode::GitFailed,
            };
            fail_all(store, code);
            return;
        }
    };
    let env = ctx.paths.git_env(GitPhase::Read);
    // The version, once (in the first tree, so that git looks nowhere else).
    let first_env = tree_env(&env, &trees[0].1.toplevel);
    let first = Git {
        spec: &spec,
        search: &search,
        env: &first_env,
        top: &trees[0].1.toplevel,
        max: limits.output,
    };
    match first.ok("version", &["version"], limits.local) {
        Ok(out) => match parse_version(&out) {
            Some(v) if v >= MIN_VERSION => {}
            v => {
                log::info!("git が古すぎるか、版を読めません: {v:?}");
                fail_all(store, UpdateCode::GitTooOld);
                return;
            }
        },
        Err(f) => {
            log::info!(
                "git の版を確かめられませんでした({}): {}",
                f.code.as_str(),
                f.output
            );
            fail_all(store, f.code);
            return;
        }
    }
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<(String, GitRecord)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..PARALLEL.min(trees.len()) {
            s.spawn(|| {
                loop {
                    if ctx.cancelled() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((key, f)) = trees.get(i) else {
                        break;
                    };
                    let env = tree_env(&env, &f.toplevel);
                    let git = Git {
                        spec: &spec,
                        search: &search,
                        env: &env,
                        top: &f.toplevel,
                        max: limits.output,
                    };
                    let rec = check_tree(&git, f, limits, &checked_at);
                    found
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((key.clone(), rec));
                }
            });
        }
    });
    for (key, rec) in found.into_inner().unwrap_or_else(|e| e.into_inner()) {
        store.git.insert(key, rec);
    }
}

/// Why acm does not check a working tree at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// No `HEAD` was read from its files (no fingerprint).
    NoHead,
    /// Its references are in a reftable (no fingerprint either).
    Reftable,
    /// Its `.git` is not a folder right in the toplevel (a submodule,
    /// another worktree, or a `.git` elsewhere).
    NotDir,
    /// The toplevel is a home folder or above one.
    Home,
}

/// Whether acm leaves the working tree of `f` unchecked (nothing is
/// recorded for it).
fn unchecked_tree(f: &GitFacts, ceilings: &[PathBuf]) -> Option<Skip> {
    if f.head.is_none() {
        return Some(Skip::NoHead);
    }
    let dot_git = f.toplevel.join(".git");
    if !dot_git.is_dir() || !names::same(&f.git_dir, &dot_git) {
        return Some(Skip::NotDir);
    }
    if dot_git.join("reftable").is_dir() {
        return Some(Skip::Reftable);
    }
    if ceilings.iter().any(|c| names::contains(&f.toplevel, c)) {
        return Some(Skip::Home);
    }
    None
}

/// The environment of git in the working tree `top`: `base`, and git looks
/// for the repository in `top` only, never in a folder above it
/// (`GIT_CEILING_DIRECTORIES` is its parent).
fn tree_env(base: &ChildEnv, top: &Path) -> ChildEnv {
    let mut env = base.clone();
    if let Some(parent) = top.parent() {
        env.vars.push((
            "GIT_CEILING_DIRECTORIES".into(),
            strip_verbatim(&parent.to_string_lossy()).into(),
        ));
    }
    env
}

// ---- what a record says -----------------------------------------------------------------

/// What a stored check of a working tree says about one of its skills,
/// for the list (`state::overlay`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitView {
    pub state: UpdateState,
    /// `HEAD` (7 digits).
    pub current: Option<String>,
    /// The remote's commit (7 digits), when it differs.
    pub latest: Option<String>,
    /// How many commits the remote has that `HEAD` has not (when known).
    pub behind: Option<u32>,
    /// Why the check failed.
    pub problem: Option<Text>,
    /// The check worked; what it found besides (an update acm will refuse,
    /// how many commits).
    pub note: Option<Text>,
}

/// Codes that stop an update but not the check.
fn blocks_update_only(code: UpdateCode) -> bool {
    matches!(code, UpdateCode::GitDirty | UpdateCode::GitLocked)
}

/// What `rec` says about a skill of the working tree `facts` describes:
/// `None` when the record is not about the `HEAD` the scan read (the tree
/// changed since, or has no fingerprint).
pub fn view(rec: &GitRecord, facts: &GitFacts) -> Option<GitView> {
    let head = facts.head.as_deref()?;
    if rec.head.as_deref() != Some(head) {
        return None;
    }
    let code = rec.error.as_deref().and_then(UpdateCode::parse);
    let mut v = GitView {
        state: UpdateState::Unchecked,
        current: Some(short(head)),
        latest: None,
        behind: None,
        problem: None,
        note: None,
    };
    if let Some(c) = code.filter(|c| !blocks_update_only(*c)) {
        v.problem = Some(code_text(c));
        return Some(v);
    }
    if rec.error.is_some() && code.is_none() {
        // A code this acm does not know (a newer one wrote it).
        v.problem = Some(code_text(UpdateCode::GitFailed));
        return Some(v);
    }
    let differs = rec.remote_sha.as_deref().filter(|r| *r != head).map(short);
    let mut notes: Vec<Text> = Vec::new();
    match rec.relation {
        Relation::Same => v.state = UpdateState::Latest,
        Relation::Behind => {
            v.state = UpdateState::Available;
            v.latest = differs;
            v.behind = rec.behind;
            notes.push(behind_text(rec.behind));
        }
        Relation::Ahead => {
            v.state = UpdateState::Latest;
            notes.push(code_text(UpdateCode::GitAhead));
        }
        Relation::Diverged => {
            v.state = UpdateState::Available;
            v.latest = differs;
            notes.push(code_text(UpdateCode::GitDiverged));
        }
        Relation::Unknown => return Some(v),
    }
    notes.extend(code.map(code_text));
    if !notes.is_empty() {
        v.note = Some(Text::sentences(&notes));
    }
    Some(v)
}

/// How many commits the remote has that the working tree has not.
fn behind_text(n: Option<u32>) -> Text {
    match n {
        None => crate::text!(
            "リモートに新しいコミットがあります(件数は取得してから分かります)",
            "The remote has new commits (their number is known once they are fetched)"
        ),
        Some(1) => crate::text!(
            "リモートに新しいコミットが {n} 件あります",
            "The remote has {n} new commit",
            n = 1u32,
        ),
        Some(n) => crate::text!(
            "リモートに新しいコミットが {n} 件あります",
            "The remote has {n} new commits",
            n = n,
        ),
    }
}

/// The reason a check of a working tree gives for a code, without an end.
pub fn code_text(code: UpdateCode) -> Text {
    match code {
        UpdateCode::GitDirty => crate::text!(
            "追跡しているファイルに未コミットの変更があるため、更新しません",
            "acm does not update it because tracked files have uncommitted changes"
        ),
        UpdateCode::GitLocked => crate::text!(
            "ほかの git が作業中のため(.git/index.lock があります)、更新しません",
            "acm does not update it because another git process is running (.git/index.lock exists)"
        ),
        UpdateCode::GitDetached => crate::text!(
            "HEAD が枝の上にないため(分離 HEAD)、確かめません",
            "acm does not check it because HEAD is not on a branch (detached HEAD)"
        ),
        UpdateCode::GitNoUpstream => crate::text!(
            "枝に追跡先(upstream)が無いため、確かめません",
            "acm does not check it because the branch has no upstream"
        ),
        UpdateCode::GitLocalUpstream => crate::text!(
            "追跡先が手元の枝のため、確かめません",
            "acm does not check it because its upstream is a local branch"
        ),
        UpdateCode::GitUpstreamGone => crate::text!(
            "追跡先の枝がリモートにありません",
            "The upstream branch is no longer on the remote"
        ),
        UpdateCode::GitDiverged => crate::text!(
            "履歴が分かれているため、早送りできません",
            "The histories have diverged, so it cannot fast-forward"
        ),
        UpdateCode::GitAhead => crate::text!(
            "手元に、リモートに無いコミットがあります",
            "The working tree has commits that the remote does not have"
        ),
        UpdateCode::GitAuth => crate::text!(
            "git が認証を求めたため、止めました",
            "acm stopped because git asked for credentials"
        ),
        UpdateCode::FetchFailed => crate::text!(
            "リモートに接続できませんでした",
            "Could not connect to the remote"
        ),
        UpdateCode::GitTimeout => crate::text!(
            "git が時間内に終わらなかったため、止めました",
            "acm stopped git because it did not finish in time"
        ),
        UpdateCode::GitUnsafeDir => crate::text!(
            "git がこのリポジトリの持ち主を信頼していません(dubious ownership)",
            "git does not trust the owner of this repository (dubious ownership)"
        ),
        UpdateCode::GitMissing => crate::text!("git が見つかりません", "git was not found"),
        UpdateCode::GitTooOld => crate::text!(
            "git が古すぎます(2.40 以上が必要です)",
            "git is too old (acm needs 2.40 or later)"
        ),
        UpdateCode::GitShallow => crate::text!(
            "浅いクローン(shallow clone)のため、確かめません",
            "acm does not check it because it is a shallow clone"
        ),
        _ => crate::text!("git が失敗しました", "git failed"),
    }
}

/// What a check of a working tree asks over the network (said before it
/// runs): the remote's host, or a remote on this PC.
pub fn network_note(host: Option<&str>) -> Text {
    match host {
        Some(host) => crate::text!(
            "git が {host} に問い合わせます(acm の許可リストの外です)",
            "git asks {host} (outside acm’s allow list)",
            host = host,
        ),
        None => crate::text!(
            "git がこの PC にあるリモートを読みます",
            "git reads its remote on this PC"
        ),
    }
}

// ---- the settings that start programs -------------------------------------------------------

/// A setting of the working tree that makes git start a program or read
/// another file, by name and scope (never its value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigName {
    /// `system`, `global`, `local`, `worktree`.
    pub scope: String,
    /// The key, with any address in it masked.
    pub name: String,
}

/// The keys [`disclosed_config`] looks for (git's canonical form: section
/// and key in lower case).
pub const DISCLOSED_CONFIG: &str = r"^(core\.sshcommand|core\.gitproxy|core\.askpass|credential\..*|filter\..*|remote\..*\.uploadpack|url\..*\.insteadof|include\.path|includeif\..*\.path)$";

/// The settings of the working tree at `top` that start programs (ssh,
/// credential helpers, filters, a proxy, an askpass, an upload program) or
/// change where git goes or what it reads (`url.*.insteadOf`, includes):
/// names and scopes only, for the confirmation of a plan. acm's own `-c`
/// settings are left out.
pub fn disclosed_config(paths: &Paths, top: &Path) -> Result<Vec<ConfigName>, UpdateCode> {
    let search = paths.cli_search();
    let spec = cli::resolve_in("git", &search).map_err(|e| match e {
        ResolveError::NotFound(_) => UpdateCode::GitMissing,
        _ => UpdateCode::GitFailed,
    })?;
    let env = tree_env(&paths.git_env(GitPhase::Read), top);
    let limits = GitLimits::default();
    let git = Git {
        spec: &spec,
        search: &search,
        env: &env,
        top,
        max: limits.output,
    };
    let out = git
        .run(
            "config",
            &[
                "config",
                "-z",
                "--show-scope",
                "--name-only",
                "--get-regexp",
                DISCLOSED_CONFIG,
            ],
            limits.local,
        )
        .map_err(|f| f.code)?;
    match out.code {
        Some(0) => Ok(parse_config_names(&out.stdout)),
        // Nothing matches.
        Some(1) => Ok(Vec::new()),
        _ => Err(Failed::from_output("config", &out).code),
    }
}

/// `config -z --show-scope --name-only` output: scope and key, each ended
/// by NUL (a tab between them in some versions).
fn parse_config_names(out: &str) -> Vec<ConfigName> {
    let mut fields: Vec<&str> = Vec::new();
    for rec in out.split('\0').filter(|r| !r.is_empty()) {
        match rec.split_once('\t') {
            Some((a, b)) => fields.extend([a, b]),
            None => fields.push(rec),
        }
    }
    let mut names: Vec<ConfigName> = Vec::new();
    for pair in fields.chunks(2) {
        let [scope, name] = pair else { continue };
        if *scope == "command" {
            continue;
        }
        let c = ConfigName {
            scope: scope.to_string(),
            name: mask_config_name(name),
        };
        if !names.contains(&c) {
            names.push(c);
        }
    }
    names
}

/// A key with an address in its middle part (`credential.<url>.helper`,
/// `url.<base>.insteadof`) masked.
fn mask_config_name(name: &str) -> String {
    let (Some(first), Some(last)) = (name.find('.'), name.rfind('.')) else {
        return name.to_string();
    };
    if first >= last {
        return name.to_string();
    }
    let sub = &name[first + 1..last];
    if sub.contains("://") || sub.contains('@') {
        format!("{}.{}.{}", &name[..first], mask_url(sub), &name[last + 1..])
    } else {
        name.to_string()
    }
}

// ---- plans (stage 2) ----------------------------------------------------------------------

/// A plan that fast-forwards the working tree of `asset`. (Stage 2: not
/// yet.)
pub fn plan(
    _ctx: &CheckCtx<'_>,
    _scan: &AssetsResponse,
    _asset: &Asset,
) -> Result<Plan, UpdateError> {
    Err(UpdateError::not_updatable(super::not_yet()))
}

/// Right before the merge (or the reset): `HEAD`, the branch and the
/// tracked files are as planned. (Stage 2: not yet.)
pub fn precheck(_paths: &Paths, _cmd: &CliCommand) -> Result<GitBefore, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}

/// After the merge (or the reset): `HEAD` is the planned commit, on the
/// same branch. (Stage 2: not yet.)
pub fn verify(
    _paths: &Paths,
    _cmd: &CliCommand,
    _out: &RunOutput,
    _before: &GitBefore,
) -> Result<Verified, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        for ok in ["origin", "up-stream", "a.b_c"] {
            assert!(valid_remote(ok), "{ok}");
        }
        for bad in ["", "-x", "a b", "a/b", "x;y", "ü"] {
            assert!(!valid_remote(bad), "{bad}");
        }
        for ok in ["main", "feature/x", "v1.2", "a_b-c"] {
            assert!(valid_branch(ok), "{ok}");
            assert!(valid_remote_ref(&format!("refs/heads/{ok}")), "{ok}");
        }
        for bad in [
            "", "a..b", "a//b", "/a", "a/", "-a", "a/-b", "a b", "a~1", "ä",
        ] {
            assert!(!valid_branch(bad), "{bad}");
        }
        assert!(!valid_remote_ref("refs/tags/v1"));
        assert!(!valid_remote_ref("main"));
        assert!(valid_sha(&"a".repeat(40)));
        assert!(valid_sha(&"0".repeat(64)));
        assert!(!valid_sha(&"A".repeat(40)));
        assert!(!valid_sha(&"a".repeat(39)));
        assert!(!valid_sha("HEAD"));
    }

    #[test]
    fn local_and_remote_addresses() {
        for local in [
            "file:///C:/x/up.git",
            "FILE://srv/x",
            r"C:\x\up.git",
            "C:/x/up.git",
            "/srv/up.git",
            r"\\server\share\up.git",
            "../up.git",
            "up.git",
        ] {
            assert!(is_local_url(local), "{local}");
            assert_eq!(remote_host(local), None, "{local}");
        }
        for (remote, host) in [
            ("https://github.com/o/r.git", "github.com"),
            (
                "https://user:TOKEN@GitHub.com:8443/o/r.git?x=1",
                "github.com",
            ),
            ("ssh://git@host.example/o/r", "host.example"),
            ("git@github.com:o/r.git", "github.com"),
            ("host.example:o/r", "host.example"),
        ] {
            assert!(!is_local_url(remote), "{remote}");
            assert_eq!(remote_host(remote).as_deref(), Some(host), "{remote}");
        }
    }

    #[test]
    fn git_messages_are_masked_for_the_log() {
        let m = mask_output(
            "fatal: unable to access 'https://user:TOKEN@host.example/x.git/?q=SECRET': \
             The requested URL returned error: 403\nhint: C:\\Users\\someone\\repo",
        );
        assert!(
            !m.contains("TOKEN") && !m.contains("SECRET") && !m.contains("someone"),
            "{m}"
        );
        assert!(m.contains("host.example"), "{m}");
        assert!(!m.contains('\n'));
        let m = mask_output("fatal: could not read from git@host.example:o/r.git");
        assert!(!m.contains("git@"), "{m}");
        // measured: git leaves the password out of this message, the query in
        let m =
            mask_output("fatal: Authentication failed for 'http://127.0.0.1:5/x.git?k=SECRET/'");
        assert_eq!(
            m,
            "fatal: Authentication failed for 'http://127.0.0.1:5/x.git?…'"
        );
        assert!(mask_output(&"x ".repeat(1000)).chars().count() <= 401);
    }

    #[test]
    fn git_errors_are_told_apart() {
        for (msg, code) in [
            (
                "fatal: detected dubious ownership in repository at 'C:/x'",
                UpdateCode::GitUnsafeDir,
            ),
            (
                "fatal: could not read Username for 'http://127.0.0.1:1': terminal prompts disabled",
                UpdateCode::GitAuth,
            ),
            (
                "git@host: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                UpdateCode::GitAuth,
            ),
            // measured: Git 2.53 with an empty core.askPass and no prompt
            (
                "fatal: unable to get password from user",
                UpdateCode::GitAuth,
            ),
            (
                "fatal: unable to access 'http://127.0.0.1:1/x/': Failed to connect to 127.0.0.1 port 1",
                UpdateCode::FetchFailed,
            ),
            (
                "fatal: unable to access 'http://h/x/': Operation too slow. Less than 1000 bytes/sec",
                UpdateCode::GitTimeout,
            ),
            (
                "fatal: Unable to create 'C:/x/.git/index.lock': File exists.",
                UpdateCode::GitLocked,
            ),
            ("fatal: something else", UpdateCode::GitFailed),
        ] {
            assert_eq!(classify(msg), code, "{msg}");
        }
    }

    #[test]
    fn versions() {
        assert_eq!(
            parse_version("git version 2.53.0.windows.2\n"),
            Some((2, 53))
        );
        assert_eq!(parse_version("git version 2.39.5"), Some((2, 39)));
        assert_eq!(parse_version("nonsense"), None);
        assert!((2, 39) < MIN_VERSION && (2, 40) >= MIN_VERSION && (3, 0) > MIN_VERSION);
    }

    #[test]
    fn status_is_read() {
        let sha = "a".repeat(40);
        let out = format!(
            "# branch.oid {sha}\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +0 -0\0\
             1 .M N... 100644 100644 100644 {sha} {sha} skills/a b/SKILL.md\0\
             2 R. N... 100644 100644 100644 {sha} {sha} R100 new name.md\0old name.md\0"
        );
        let st = parse_status(&out);
        assert_eq!(st.oid.as_deref(), Some(sha.as_str()));
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.changed, ["skills/a b/SKILL.md", "new name.md"]);
        let st = parse_status("# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!((st.oid, st.branch, st.changed.len()), (None, None, 0));
    }

    #[test]
    fn the_remote_commit_is_the_exact_ref() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let out = format!("{a}\trefs/heads/x/refs/heads/main\n{b}\trefs/heads/main\n");
        assert_eq!(remote_commit(&out, "refs/heads/main"), Some(b));
        assert_eq!(remote_commit(&out, "refs/heads/dev"), None);
        assert_eq!(
            remote_commit("HEAD\trefs/heads/main\n", "refs/heads/main"),
            None
        );
    }

    #[test]
    fn config_names_are_masked_and_acms_own_left_out() {
        let out = "local\0core.sshcommand\0command\0core.askpass\0global\0credential.https://user:TOKEN@host.example.helper\0local\0url.https://TOKEN@host.example/.insteadof\0local\0core.sshcommand\0";
        let got = parse_config_names(out);
        let names: Vec<(&str, &str)> = got
            .iter()
            .map(|c| (c.scope.as_str(), c.name.as_str()))
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert_eq!(names[0], ("local", "core.sshcommand"));
        assert!(names.iter().all(|(_, n)| !n.contains("TOKEN")), "{names:?}");
        assert!(names[1].1.starts_with("credential.") && names[1].1.ends_with(".helper"));
        assert_eq!(
            parse_config_names("global\tinclude.path\0")[0],
            ConfigName {
                scope: "global".into(),
                name: "include.path".into()
            }
        );
    }

    fn facts(head: &str) -> GitFacts {
        GitFacts {
            toplevel: PathBuf::from("C:/r"),
            git_dir: PathBuf::from("C:/r/.git"),
            head: Some(head.to_string()),
            branch: Some("main".into()),
        }
    }

    #[test]
    fn what_a_record_says() {
        let head = "1".repeat(40);
        let up = "2".repeat(40);
        let rec = |relation, behind, error: Option<UpdateCode>| GitRecord {
            checked_at: "2026-11-29T00:00:00Z".into(),
            head: Some(head.clone()),
            branch: Some("main".into()),
            remote: Some("origin".into()),
            host: Some("github.com".into()),
            remote_sha: Some(up.clone()),
            relation,
            behind,
            error: error.map(|c| c.as_str().to_string()),
        };
        let f = facts(&head);
        let v = view(&rec(Relation::Behind, Some(3), None), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert_eq!(v.current.as_deref(), Some("1111111"));
        assert_eq!(v.latest.as_deref(), Some("2222222"));
        assert_eq!(v.behind, Some(3));
        assert_eq!(v.note.unwrap().en(), "The remote has 3 new commits.");
        let v = view(&rec(Relation::Behind, None, Some(UpdateCode::GitDirty)), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert!(v.problem.is_none());
        assert!(v.note.unwrap().en().contains("uncommitted changes"));
        let v = view(&rec(Relation::Ahead, None, None), &f).unwrap();
        assert_eq!(v.state, UpdateState::Latest);
        let v = view(&rec(Relation::Diverged, None, None), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert!(v.note.unwrap().en().contains("diverged"));
        let v = view(&rec(Relation::Unknown, None, Some(UpdateCode::GitAuth)), &f).unwrap();
        assert_eq!(v.state, UpdateState::Unchecked);
        assert_eq!(
            v.problem.unwrap().en(),
            "acm stopped because git asked for credentials"
        );
        let mut unknown = rec(Relation::Unknown, None, None);
        unknown.error = Some("git_from_the_future".into());
        assert!(view(&unknown, &f).unwrap().problem.is_some());
        // Another HEAD (updated outside acm), or none: not laid over.
        assert_eq!(view(&rec(Relation::Same, None, None), &facts(&up)), None);
        let mut none = facts(&head);
        none.head = None;
        assert_eq!(view(&rec(Relation::Same, None, None), &none), None);
        let v = view(&rec(Relation::Same, None, None), &f).unwrap();
        assert_eq!(
            (v.state, v.latest, v.note),
            (UpdateState::Latest, None, None)
        );
    }

    #[test]
    fn trees_acm_does_not_check() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("r");
        std::fs::create_dir_all(top.join(".git")).unwrap();
        let mut f = GitFacts {
            toplevel: top.clone(),
            git_dir: top.join(".git"),
            head: Some("1".repeat(40)),
            branch: Some("main".into()),
        };
        assert_eq!(unchecked_tree(&f, &[]), None);
        // The home or a folder above it.
        assert_eq!(
            unchecked_tree(&f, std::slice::from_ref(&top)),
            Some(Skip::Home)
        );
        assert_eq!(unchecked_tree(&f, &[top.join("home")]), Some(Skip::Home));
        assert_eq!(unchecked_tree(&f, &[tmp.path().join("other")]), None);
        std::fs::create_dir_all(top.join(".git/reftable")).unwrap();
        assert_eq!(unchecked_tree(&f, &[]), Some(Skip::Reftable));
        f.head = None;
        assert_eq!(unchecked_tree(&f, &[]), Some(Skip::NoHead));
        let mut file = f.clone();
        file.head = Some("1".repeat(40));
        file.git_dir = tmp.path().join("gitfile");
        std::fs::write(&file.git_dir, "gitdir: elsewhere").unwrap();
        assert_eq!(unchecked_tree(&file, &[]), Some(Skip::NotDir));
    }
}
