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
//! Every command gets [`crate::cli::git_config_args`] (no hooks: git looks
//! for them in acm's empty folder `~/.acm/no-hooks` only, checked before
//! each run ([`no_hooks`]); no fsmonitor, no prompt) and
//! [`crate::paths::Paths::git_env`] for reading (no optional locks, no
//! object fetched on its own), and runs only in a tree whose `.git` folder
//! is right in its toplevel, with that toplevel's parent as
//! `GIT_CEILING_DIRECTORIES` ([`tree_env`]): git never looks for a
//! repository above it (a home kept in git, the real profile of a test).
//! A partial clone (`--filter`) is neither checked nor updated: git would
//! fetch the objects it lacks from the remote on its own.
//! Each command has its own time limit ([`GitLimits`]). Output cut at the
//! limit gives no result (`git_failed`; `too_large` for a plan), since
//! what was cut could change the answer. git's messages go to the log only
//! masked ([`mask_output`]: addresses without user, password or query,
//! user folders hidden); the records ([`super::state::GitRecord`]) hold
//! codes, commits and the host only.
//!
//! A record is laid over the list ([`view`]) only while the `HEAD` read
//! from the files of `.git` is still the one checked. A repository whose
//! references are kept as a reftable has no such fingerprint and is not
//! checked.
//!
//! A plan ([`plan`], P5c) reads the tree as a check does and refuses what
//! stops an update (uncommitted changes in tracked files with their paths,
//! a lock, a detached `HEAD`, no upstream, a shallow clone, a tree that
//! holds the settings of acm or of a harness). It asks the remote for its
//! commit `X` (`ls-remote`), then fetches the objects only (`-c
//! fetch.bundleURI= fetch --refmap= --no-tags --no-recurse-submodules
//! --no-write-fetch-head --no-auto-maintenance`: no ref, no `FETCH_HEAD`,
//! no bundle list; this writes to `.git/objects` before the person
//! confirms, and a fetch stopped halfway may leave a `tmp_pack` there).
//! `X` must be here then (`remote_moved` otherwise, a new plan gets
//! through) and descend from `HEAD` (`git_ahead` when `HEAD` descends from
//! it instead, `git_diverged` otherwise). What the fast-forward brings is
//! read before the person confirms: the commits (at most [`MAX_COMMITS`],
//! their subjects on one line, not translated), the files (`diff --raw`: a
//! new symbolic link is `git_symlink`, a submodule `git_gitlink`; files
//! that become or stop being executable are named), their `filter`
//! attribute at `X` (`check-attr --source`, in as many runs as the length
//! of a Windows command line needs: `lfs` is `git_lfs`, any other filter
//! `git_filter`), names at `X` that differ only in case in the folders it
//! adds files to (one file on Windows: refused, [`case_collision`]),
//! folders on the way to its files that are links or junctions (git would
//! write through them, outside the tree: refused, [`way`]), the skills
//! whose `SKILL.md` gets another name or goes away, the settings that
//! start programs ([`disclosed_config`]), the hooks the repository has,
//! and files here that are not tracked but in the way of files the update
//! adds. A remote on a share (a UNC path, `file://server/…`, a mapped
//! network drive) is reached over the network like any other.
//!
//! Its one command is `git -c merge.autoStash=false -c
//! branch.<branch>.mergeOptions= merge --ff-only --no-overwrite-ignore
//! --no-edit --no-stat X` in the toplevel ([`command`],
//! [`Expect::GitFastForward`]): git never overwrites an ignored or
//! untracked file, nor anything when the histories diverged, and the
//! branch's own merge options (`--squash`, ...) do not apply. Right before
//! it ([`precheck`]) `HEAD`, the branch, the clean tracked files, `X`, the
//! folders of acm and the harnesses and the links on the way are read
//! again (`stale` otherwise, and nothing runs), and no other git may hold
//! `.git/index.lock` (`git_locked`). After it
//! ([`verify`]) `HEAD` must be `X` on the same branch; changes git shows
//! in tracked files then are a caution only (a new `.gitattributes` can
//! make them appear). A failure is not undone: acm says where `HEAD` is,
//! and a command stopped at its time limit may leave the tree partway with
//! its `index.lock` (acm removes and repairs nothing).
//!
//! No file is copied to the backup: the commit before the update stays in
//! the history and the reflog, and the backup's subject records where
//! (`GitUndo`: toplevel, `.git`, branch, remote, host, from, to, the
//! assets). Its undo is `git reset --keep <from>`
//! ([`Expect::GitResetKeep`], made by [`command`] as well, planned by
//! [`super::restore`]; [`precheck`] and [`verify`] check it the same way,
//! without asking for clean files: `--keep` itself stops before it would
//! lose a change to a file it changes). `--keep` does overwrite an ignored
//! file where it puts a file back (measured with Git 2.53), so right before
//! it nothing may be at the paths it creates (`stale` otherwise); when git
//! stops for a change of the person's, [`verify`] says so.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::cli::{self, ChildEnv, LaunchSpec, ResolveError, RunError, RunLimits, RunOutput};
use crate::market::text::line;
use crate::model::{
    Asset, AssetsResponse, GitFacts, HarnessId, Origin, UpdateCode, UpdateMethod, UpdateState,
};
use crate::paths::{GitPhase, Paths};
use crate::scan::frontmatter::{self, Parsed};
use crate::scan::mcp::mask_url;
use crate::scan::util::{Display, iso8601, mask_user_dirs, strip_verbatim};
use crate::text::Text;
use crate::text::update::{git_plan, git_restore};
use crate::write::display::MAX_FOLDER_PATHS;
use crate::write::engine::{CliCommand, Expect, Plan, PlanKind, WriteError};
use crate::write::subject::{GitUndo, Subject, UpdateSubject};

use super::names;
use super::state::{GitRecord, Relation, Store};
use super::{
    CheckCtx, CheckPart, CommitInfo, Commits, GitPlanInfo, NetworkUse, OutcomeKind, UndoScope,
    UpdateError, UpdateOutcome, UpdatePlanInfo, Verified,
};

/// The oldest git acm runs (`check-attr --source` of the plans).
pub const MIN_VERSION: (u32, u32) = (2, 40);

/// Working trees checked at the same time.
pub const PARALLEL: usize = 4;

/// Commits a plan lists (all are counted).
pub const MAX_COMMITS: usize = 50;

/// Time limit of the fast-forward of an update.
pub const MERGE_TIMEOUT: Duration = Duration::from_secs(300);

/// Time limit of `reset --keep`, the undo of an update.
pub const RESET_TIMEOUT: Duration = Duration::from_secs(120);

/// Characters of a command line on Windows (32,767), less some room.
pub const MAX_COMMAND_LINE: usize = 32_000;

/// `SKILL.md` files of the listed skills whose names a plan compares.
const MAX_SKILL_FILES: usize = 50;

/// Characters of a commit subject or a file name kept.
const MAX_LINE: usize = 200;

/// The limits of the git commands of a check or a plan. The time limits
/// are each command's own; a test may shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitLimits {
    /// Time of the commands that read this PC only.
    pub local: Duration,
    /// Time of `ls-remote` (asks the remote).
    pub remote: Duration,
    /// Time of the plan's `fetch`.
    pub fetch: Duration,
    /// Output kept of each stream of a command (`status` lists the changed
    /// files); a command that prints more gives no answer.
    pub output: usize,
    /// Characters of one command line (the paths of `check-attr` are split
    /// to stay within it).
    pub command_line: usize,
}

impl Default for GitLimits {
    fn default() -> Self {
        GitLimits {
            local: Duration::from_secs(20),
            remote: Duration::from_secs(60),
            fetch: Duration::from_secs(120),
            output: 1024 * 1024,
            command_line: MAX_COMMAND_LINE,
        }
    }
}

/// What [`precheck`] found right before a git command, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitBefore {
    /// `HEAD` (the plan's starting commit).
    pub head: String,
    /// Tracked files with changes already (an undo may run with some).
    pub changed: Vec<String>,
}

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

/// `true` for a remote git reads as a path (its `file` transport, which
/// starts `git-upload-pack` here): `file://`, a drive (`C:\`, `C:/`), an
/// absolute or UNC path, or a relative one (git's own rule: no scheme and
/// no `host:` before the first `/`). Such a remote may still be on another
/// computer (a share): [`remote_host`] says.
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

/// The server of a remote git reads as a path when it is on another
/// computer: a UNC path (`\\server\share\…`, `//server/share/…`), a
/// `file://server/…` URL, or a drive letter mapped to a network share
/// (shown as `Z:`). `None` for a folder on this PC.
fn share_host(u: &str) -> Option<String> {
    let lower = u.to_ascii_lowercase();
    let path = match lower.strip_prefix("file://") {
        // `file:///C:/x` (local), `file:////server/x` (UNC), `file://server/x`.
        Some(rest) if rest.starts_with("//") => &u[7..],
        Some(rest) if rest.starts_with('/') => &u[8..],
        Some(_) => {
            let host = u[7..].split(['/', '\\']).next().unwrap_or_default();
            return (!host.is_empty() && !host.eq_ignore_ascii_case("localhost"))
                .then(|| host.to_ascii_lowercase());
        }
        None => u,
    };
    let b = path.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let letter = b[0].to_ascii_uppercase();
        return crate::scan::mcp::drive_is_network(letter).then(|| format!("{}:", letter as char));
    }
    let unc = path
        .strip_prefix(r"\\")
        .or_else(|| path.strip_prefix("//"))?;
    // `\\?\C:\…` and `\\.\…` are paths on this PC.
    if unc.starts_with(['?', '.']) {
        return None;
    }
    let host = unc.split(['/', '\\']).next().unwrap_or_default();
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The host of a remote's address, without user, password, port or path:
/// the server of a remote on a share too ([`share_host`]). `None` for a
/// remote in a folder on this PC or an address acm cannot read.
pub fn remote_host(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() {
        return None;
    }
    if is_local_url(u) {
        return share_host(u);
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
    let out = crate::scan::mcp::mask_urls_in(s);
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
pub(crate) struct Failed {
    code: UpdateCode,
    step: &'static str,
    output: String,
    /// The command printed more than acm reads.
    cut: bool,
}

impl Failed {
    fn new(code: UpdateCode, step: &'static str) -> Self {
        Failed {
            code,
            step,
            output: String::new(),
            cut: false,
        }
    }

    /// A command that ended with an error: its code from git's message.
    fn from_output(step: &'static str, out: &RunOutput) -> Self {
        Failed {
            code: classify(&out.stderr),
            step,
            output: format!("exit {:?}: {}", out.code, mask_output(&out.stderr)),
            cut: false,
        }
    }

    pub(crate) fn code(&self) -> UpdateCode {
        self.code
    }

    /// For the log: the code, the step and git's message (masked).
    fn logged(&self) -> String {
        format!(
            "{}, {}{}",
            self.code.as_str(),
            self.step,
            if self.output.is_empty() {
                String::new()
            } else {
                format!(": {}", self.output)
            }
        )
    }
}

/// git, resolved once, run in one working tree.
pub(crate) struct Git<'a> {
    spec: &'a LaunchSpec,
    search: &'a cli::SearchEnv,
    env: &'a ChildEnv,
    top: &'a Path,
    /// acm's empty folder git looks for hooks in ([`no_hooks`]).
    hooks: &'a Path,
    /// Output kept of each stream ([`GitLimits::output`]).
    max: usize,
}

/// The step of a [`Failed`] for acm's folder without hooks that is not an
/// empty folder of its own (any more).
const NO_HOOKS_STEP: &str = "no-hooks-folder";

/// `dir` is an empty folder, not a link.
fn empty_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        && std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
}

/// acm's empty folder that git looks for hooks in
/// ([`Paths::git_no_hooks_dir`], made when it is missing), absolute with
/// its drive and without `\\?\`. git is not started while it is anything
/// but an empty folder (a hook put there would run).
pub(crate) fn no_hooks(paths: &Paths) -> Result<PathBuf, Failed> {
    let dir = PathBuf::from(strip_verbatim(&paths.git_no_hooks_dir().to_string_lossy()));
    if std::fs::symlink_metadata(&dir).is_err() {
        let _ = std::fs::create_dir_all(&dir);
    }
    if dir.is_absolute() && empty_dir(&dir) {
        Ok(dir)
    } else {
        log::warn!(
            "フックを探させる空のフォルダー {} が、acm の空のフォルダーではありません。git を起動しません",
            mask_user_dirs(&dir.to_string_lossy())
        );
        Err(Failed::new(UpdateCode::GitFailed, NO_HOOKS_STEP))
    }
}

impl Git<'_> {
    /// Runs `git -C <top> <safe settings> <rest>`, while the folder of
    /// hooks is still empty. Output cut at the limit is no answer.
    fn run(
        &self,
        step: &'static str,
        rest: &[&str],
        timeout: Duration,
    ) -> Result<RunOutput, Failed> {
        if !empty_dir(self.hooks) {
            return Err(Failed::new(UpdateCode::GitFailed, NO_HOOKS_STEP));
        }
        let args = cli::git_args(self.top, self.hooks, rest)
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
                cut: true,
            }),
            Ok(out) => Ok(out),
            Err(RunError::Timeout(..)) => Err(Failed::new(UpdateCode::GitTimeout, step)),
            Err(e) => Err(Failed {
                code: UpdateCode::GitFailed,
                step,
                output: e.to_string(),
                cut: false,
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

    /// The characters of a command line of `rest` (as Windows quotes each
    /// argument, at worst).
    fn line_len(&self, rest: &[&str]) -> usize {
        let fixed = cli::git_args(self.top, self.hooks, &[]).unwrap_or_default();
        arg_len(&self.spec.program.to_string_lossy())
            + self
                .spec
                .args
                .iter()
                .map(|a| arg_len(&a.to_string_lossy()))
                .sum::<usize>()
            + fixed.iter().map(|a| arg_len(a)).sum::<usize>()
            + rest.iter().map(|a| arg_len(a)).sum::<usize>()
    }
}

/// The characters one argument takes on a Windows command line, at worst:
/// its UTF-16 units, the quotes and the space, and each `"` or `\`
/// escaped.
fn arg_len(s: &str) -> usize {
    s.encode_utf16().count() + 3 + s.chars().filter(|c| matches!(c, '"' | '\\')).count()
}

/// git resolved on the search path of `paths`, or the code of why not.
fn resolve(paths: &Paths) -> Result<(cli::SearchEnv, LaunchSpec), UpdateCode> {
    let search = paths.cli_search();
    match cli::resolve_in("git", &search) {
        Ok(spec) => Ok((search, spec)),
        Err(e) => {
            log::info!("git を起動できません: {e}");
            Err(match e {
                ResolveError::NotFound(_) => UpdateCode::GitMissing,
                _ => UpdateCode::GitFailed,
            })
        }
    }
}

/// `git version` is [`MIN_VERSION`] or later.
pub(crate) fn version_ok(git: &Git<'_>, limits: GitLimits) -> Result<(), Failed> {
    let out = git.ok("version", &["version"], limits.local)?;
    match parse_version(&out) {
        Some(v) if v >= MIN_VERSION => Ok(()),
        v => {
            log::info!("git が古すぎるか、版を読めません: {v:?}");
            Err(Failed::new(UpdateCode::GitTooOld, "version"))
        }
    }
}

// ---- reading a working tree ----------------------------------------------------------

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

/// What steps 1 and 2 read: `HEAD`, its branch, the tracked files that
/// changed, and whether another git holds the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub(crate) head: String,
    pub(crate) branch: Option<String>,
    /// Tracked files with changes (relative to the toplevel, with `/`).
    pub(crate) changed: Vec<String>,
    pub(crate) locked: bool,
}

/// Steps 1 and 2 in the tree `top` (whose `.git` folder is `git_dir`).
fn read_head(git: &Git<'_>, top: &Path, git_dir: &Path, limits: GitLimits) -> Result<Head, Failed> {
    // 1. The tree is the one acm expects, with all its history.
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
    let [shown_top, shown_dir, shallow, ..] = lines.as_slice() else {
        return Err(Failed::new(UpdateCode::GitFailed, "rev-parse-output"));
    };
    if !names::same(Path::new(shown_top), top) || !names::same(Path::new(shown_dir), git_dir) {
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
    Ok(Head {
        head,
        branch: st.branch,
        changed: st.changed,
        locked: git_dir.join("index.lock").exists(),
    })
}

/// The upstream of a branch (steps 3 and 4).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Upstream {
    remote: String,
    /// `refs/heads/<branch>` on the remote.
    remote_ref: String,
    /// A remote git reads as a path (read with
    /// `--upload-pack=git-upload-pack`), on this PC or on a share.
    local: bool,
    /// The remote's host only (the server of a share too; `None` for a
    /// folder on this PC: no network).
    host: Option<String>,
}

/// Steps 3 and 4 for `branch`.
fn read_upstream(git: &Git<'_>, branch: &str, limits: GitLimits) -> Result<Upstream, Failed> {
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
    let first = out.lines().next().unwrap_or("");
    let (remote, remote_ref) = first.split_once('\0').unwrap_or((first, ""));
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
    // 4. Its address (not asked over the network): the host only is kept.
    let url = git.ok("get-url", &["ls-remote", "--get-url", remote], limits.local)?;
    let url = url.trim();
    Ok(Upstream {
        remote: remote.to_string(),
        remote_ref: remote_ref.to_string(),
        local: is_local_url(url),
        host: remote_host(url),
    })
}

/// The commit of `remote_ref` in the output of `ls-remote`.
fn remote_commit(out: &str, remote_ref: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let (sha, name) = l.split_once('\t')?;
        (name.trim() == remote_ref && valid_sha(sha.trim())).then(|| sha.trim().to_string())
    })
}

/// Step 5: the remote's commit of the upstream branch.
fn remote_tip(git: &Git<'_>, up: &Upstream, limits: GitLimits) -> Result<String, Failed> {
    let mut args = vec!["ls-remote", "--exit-code"];
    if up.local {
        args.push("--upload-pack=git-upload-pack");
    }
    args.extend([up.remote.as_str(), up.remote_ref.as_str()]);
    let out = git.run("ls-remote", &args, limits.remote)?;
    let sha = match out.code {
        Some(0) => remote_commit(&out.stdout, &up.remote_ref),
        Some(2) => None,
        _ => return Err(Failed::from_output("ls-remote", &out)),
    };
    sha.ok_or_else(|| Failed::new(UpdateCode::GitUpstreamGone, "ls-remote"))
}

/// The commit `sha` is in the repository.
pub(crate) fn has_commit(git: &Git<'_>, sha: &str, limits: GitLimits) -> Result<bool, Failed> {
    let probe = format!("{sha}^{{commit}}");
    let out = git.run("cat-file", &["cat-file", "-e", &probe], limits.local)?;
    Ok(out.code == Some(0))
}

/// `a` is `b` or one of its ancestors (`merge-base --is-ancestor`).
pub(crate) fn is_ancestor(
    git: &Git<'_>,
    a: &str,
    b: &str,
    limits: GitLimits,
) -> Result<bool, Failed> {
    let out = git.run(
        "merge-base",
        &["merge-base", "--is-ancestor", a, b],
        limits.local,
    )?;
    match out.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(Failed::from_output("merge-base", &out)),
    }
}

// ---- checks ----------------------------------------------------------------------------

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
                "git の作業ツリー {} を確認できませんでした({})",
                mask_user_dirs(&facts.toplevel.to_string_lossy()),
                f.logged()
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
    let h = read_head(git, &facts.toplevel, &facts.git_dir, limits)?;
    rec.head = Some(h.head.clone());
    rec.branch = h.branch.clone();
    let Some(branch) = h.branch else {
        return Err(Failed::new(UpdateCode::GitDetached, "detached"));
    };
    // What stands in the way of an update, kept with the result.
    let soft = if h.locked {
        Some(UpdateCode::GitLocked)
    } else if !h.changed.is_empty() {
        log::info!(
            "追跡しているファイルに未コミットの変更が {} 件あります",
            h.changed.len()
        );
        Some(UpdateCode::GitDirty)
    } else {
        None
    };
    if !valid_branch(&branch) {
        return Err(Failed::new(UpdateCode::GitFailed, "branch-name"));
    }
    let up = read_upstream(git, &branch, limits)?;
    rec.remote = Some(up.remote.clone());
    rec.host = up.host.clone();
    let remote_sha = remote_tip(git, &up, limits)?;
    rec.remote_sha = Some(remote_sha.clone());

    // 6. How HEAD and the remote's commit relate.
    let head = h.head;
    if remote_sha == head {
        rec.relation = Relation::Same;
    } else if has_commit(git, &remote_sha, limits)? {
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
        // Not fetched yet: newer (or diverged, which the plan finds out);
        // how many commits is known after fetching them.
        rec.relation = Relation::Behind;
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
                why.logged()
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
    let (search, spec) = match resolve(ctx.paths) {
        Ok(found) => found,
        Err(code) => {
            fail_all(store, code);
            return;
        }
    };
    let hooks = match no_hooks(ctx.paths) {
        Ok(h) => h,
        Err(f) => {
            fail_all(store, f.code);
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
        hooks: &hooks,
        max: limits.output,
    };
    if let Err(f) = version_ok(&first, limits) {
        log::info!("git の版を確かめられませんでした({})", f.logged());
        fail_all(store, f.code);
        return;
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
                        hooks: &hooks,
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
    /// A partial clone: git would fetch what it lacks from the remote on
    /// its own ([`crate::scan::gitdir::is_partial_clone`]).
    Partial,
    /// The toplevel is a home folder or above one.
    Home,
}

impl Skip {
    /// For the log (in Japanese).
    fn logged(self) -> &'static str {
        match self {
            Skip::NoHead => "HEAD をファイルから読めません", // i18n-allow: ログの文
            Skip::Reftable => "参照が reftable の形で、HEAD の指紋を取れません", // i18n-allow: ログの文
            Skip::NotDir => ".git がフォルダーではありません", // i18n-allow: ログの文
            Skip::Partial => "部分クローンです",               // i18n-allow: ログの文
            Skip::Home => "ホームフォルダーか、その上のフォルダーです", // i18n-allow: ログの文
        }
    }

    /// Why a plan is refused (one clause).
    fn text(self) -> Text {
        match self {
            Skip::NoHead => crate::text!(
                "HEAD を読めないため、acm では更新できません",
                "acm cannot update it because it cannot read HEAD"
            ),
            Skip::Reftable => crate::text!(
                "ref を reftable の形式で持つリポジトリのため、acm では更新できません(HEAD を読めません)",
                "acm cannot update it because the repository keeps its refs as a reftable, which acm does not read"
            ),
            Skip::NotDir => crate::text!(
                ".git がフォルダーではない(サブモジュールか worktree の)ため、acm では更新できません",
                "acm cannot update it because its .git is not a folder (a submodule or a worktree)"
            ),
            Skip::Partial => crate::text!(
                "部分クローン(--filter で作ったクローン)のため、acm では更新できません(足りないオブジェクトを git がリモートから勝手に取得するため)",
                "acm cannot update it because it is a partial clone (made with --filter): git would fetch missing objects from the remote on its own"
            ),
            Skip::Home => crate::text!(
                "作業ツリーがホームフォルダーか、その上にあるため、acm では更新できません",
                "acm cannot update it because its working tree is the home folder or above it"
            ),
        }
    }
}

/// Whether acm leaves the working tree of `f` unchecked (nothing is
/// recorded for it).
fn unchecked_tree(f: &GitFacts, ceilings: &[PathBuf]) -> Option<Skip> {
    let dot_git = f.toplevel.join(".git");
    if !dot_git.is_dir() || is_link(&dot_git) || !names::same(&f.git_dir, &dot_git) {
        return Some(Skip::NotDir);
    }
    if crate::scan::gitdir::is_partial_clone(&dot_git) {
        return Some(Skip::Partial);
    }
    // A reftable is why the scan read no `HEAD` (the more telling reason).
    if dot_git.join("reftable").is_dir() {
        return Some(Skip::Reftable);
    }
    if f.head.is_none() {
        return Some(Skip::NoHead);
    }
    if ceilings.iter().any(|c| names::contains(&f.toplevel, c)) {
        return Some(Skip::Home);
    }
    None
}

pub(crate) fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// The environment of git in the working tree `top`: `base`, and git looks
/// for the repository in `top` only, never in a folder above it
/// (`GIT_CEILING_DIRECTORIES` is its parent).
pub fn tree_env(base: &ChildEnv, top: &Path) -> ChildEnv {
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
    /// Why the check failed ([`crate::text::update::check_problem`]).
    pub problem: Option<Text>,
    /// The check worked; what it found besides (how many commits, a
    /// working tree ahead of its remote).
    pub note: Option<Text>,
    /// The check worked, but acm would refuse the update (uncommitted
    /// changes, another git running, histories that diverged).
    pub refusal: Option<Text>,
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
        refusal: None,
    };
    let problem = |c: UpdateCode| crate::text::update::check_problem(UpdateMethod::Git, c.as_str());
    if let Some(c) = code.filter(|c| !blocks_update_only(*c)) {
        v.problem = Some(problem(c));
        return Some(v);
    }
    if rec.error.is_some() && code.is_none() {
        // A code this acm does not know (a newer one wrote it).
        v.problem = Some(problem(UpdateCode::GitFailed));
        return Some(v);
    }
    let differs = rec.remote_sha.as_deref().filter(|r| *r != head).map(short);
    match rec.relation {
        Relation::Same => v.state = UpdateState::Latest,
        Relation::Behind => {
            v.state = UpdateState::Available;
            v.latest = differs;
            v.behind = rec.behind;
            v.note = Some(behind_text(rec.behind));
        }
        Relation::Ahead => {
            v.state = UpdateState::Latest;
            v.note = Some(code_text(UpdateCode::GitAhead));
        }
        Relation::Diverged => {
            v.state = UpdateState::Available;
            v.latest = differs;
            v.refusal = Some(code_text(UpdateCode::GitDiverged));
        }
        Relation::Unknown => return Some(v),
    }
    // Uncommitted changes or a lock stop the update first.
    if let Some(c) = code {
        v.refusal = Some(code_text(c));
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

/// What a working check found besides its state, or why acm would refuse
/// the update (the codes that do not fail the check), without an end. Why
/// a check failed is [`crate::text::update::check_problem`]'s.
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
        UpdateCode::GitDiverged => crate::text!(
            "履歴が分かれているため、早送りできません",
            "acm cannot fast-forward it because the histories have diverged"
        ),
        UpdateCode::GitAhead => crate::text!(
            "手元に、リモートに無いコミットがあります",
            "The working tree has commits that the remote does not have"
        ),
        c => crate::text::update::check_problem(UpdateMethod::Git, c.as_str()),
    }
}

// ---- the settings that start programs -------------------------------------------------------

/// A setting of the working tree that makes git start a program or read
/// another file, by name and scope (never its value).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigName {
    /// `system`, `global`, `local`, `worktree`.
    pub scope: String,
    /// The key, with any address in it masked.
    pub name: String,
}

/// The keys [`disclosed_config`] looks for (git's canonical form: section
/// and key in lower case).
pub const DISCLOSED_CONFIG: &str = r"^(core\.sshcommand|core\.gitproxy|core\.askpass|credential\..*|filter\..*|remote\..*\.uploadpack|url\..*\.insteadof|include\.path|includeif\..*\.path|fetch\.bundleuri|merge\.verifysignatures|gpg\..*program)$";

/// The settings of the working tree at `top` that start programs (ssh,
/// credential helpers, filters, a proxy, an askpass, an upload program, the
/// signature check of `merge.verifySignatures` with its `gpg.*program`) or
/// change where git goes or what it reads (`url.*.insteadOf`, includes, a
/// bundle list): names and scopes only, for the confirmation of a plan.
/// acm's own `-c` settings are left out.
pub fn disclosed_config(paths: &Paths, top: &Path) -> Result<Vec<ConfigName>, UpdateCode> {
    let (search, spec) = resolve(paths)?;
    let hooks = no_hooks(paths).map_err(|f| f.code)?;
    let env = tree_env(&paths.git_env(GitPhase::Read), top);
    let limits = GitLimits::default();
    let git = Git {
        spec: &spec,
        search: &search,
        env: &env,
        top,
        hooks: &hooks,
        max: limits.output,
    };
    disclosed_with(&git, limits).map_err(|f| f.code)
}

fn disclosed_with(git: &Git<'_>, limits: GitLimits) -> Result<Vec<ConfigName>, Failed> {
    let out = git.run(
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
    )?;
    match out.code {
        Some(0) => Ok(parse_config_names(&out.stdout)),
        // Nothing matches.
        Some(1) => Ok(Vec::new()),
        _ => Err(Failed::from_output("config", &out)),
    }
}

/// `config -z --show-scope --name-only` output: scope and key, each ended
/// by NUL (a tab between them in some versions).
fn parse_config_names(out: &str) -> Vec<ConfigName> {
    let mut names: Vec<ConfigName> = Vec::new();
    for (scope, name) in scope_pairs(out) {
        if scope == "command" {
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

/// The `(scope, text)` pairs of `config -z --show-scope` output (measured
/// with Git 2.53: `scope NUL text NUL`; a tab between them in some
/// versions).
fn scope_pairs(out: &str) -> Vec<(&str, &str)> {
    let mut fields: Vec<&str> = Vec::new();
    for rec in out.split('\0').filter(|r| !r.is_empty()) {
        match rec.split_once('\t') {
            Some((a, b)) => fields.extend([a, b]),
            None => fields.push(rec),
        }
    }
    fields
        .chunks(2)
        .filter_map(|p| match p {
            [a, b] => Some((*a, *b)),
            _ => None,
        })
        .collect()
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

// ---- plans (P5c) ----------------------------------------------------------------------

/// One file of `diff --raw -z --no-renames`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffEntry {
    src_mode: String,
    dst_mode: String,
    /// `A`, `D`, `M`, `T` (a change of type).
    status: char,
    /// In the repository, with `/`.
    pub(crate) path: String,
}

impl DiffEntry {
    fn action(&self) -> &'static str {
        match self.status {
            'A' => "create",
            'D' => "delete",
            _ => "edit",
        }
    }
}

/// `:<mode> <mode> <sha> <sha> <status> NUL <path> NUL`, repeated
/// (measured with Git 2.53). `None` for anything else.
fn parse_diff_raw(out: &str) -> Option<Vec<DiffEntry>> {
    let mut it = out.split('\0');
    let mut v = Vec::new();
    while let Some(head) = it.next() {
        if head.is_empty() {
            continue;
        }
        let meta = head.strip_prefix(':')?;
        let f: Vec<&str> = meta.split(' ').collect();
        let [src, dst, _, _, status] = f.as_slice() else {
            return None;
        };
        let path = it.next().filter(|p| !p.is_empty())?;
        v.push(DiffEntry {
            src_mode: src.to_string(),
            dst_mode: dst.to_string(),
            status: status.chars().next()?,
            path: path.to_string(),
        });
    }
    Some(v)
}

/// The files that change from the commit `from` to `to` (`diff --raw -z
/// --no-renames`, submodules included, no program of the settings run).
pub(crate) fn diff(
    git: &Git<'_>,
    from: &str,
    to: &str,
    limits: GitLimits,
) -> Result<Vec<DiffEntry>, Failed> {
    let out = git.ok(
        "diff",
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--ignore-submodules=none",
            "--no-ext-diff",
            "--no-textconv",
            from,
            to,
        ],
        limits.local,
    )?;
    parse_diff_raw(&out).ok_or_else(|| Failed::new(UpdateCode::GitFailed, "diff-output"))
}

/// The tracked files git sees as changed without looking at their
/// contents again (`diff-files --name-only -z`: no refresh, nothing
/// written): those with changes, and those only touched since git last
/// looked (same bytes, a new time). `status` reads the contents and lists
/// the first only; `reset --keep` stops at both (measured with Git 2.53).
pub(crate) fn touched(git: &Git<'_>, limits: GitLimits) -> Result<Vec<String>, Failed> {
    let out = git.ok(
        "diff-files",
        &["diff-files", "--name-only", "-z", "--ignore-submodules=all"],
        limits.local,
    )?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect())
}

/// What stands where a git command writes in the working tree `top`: the
/// files of `diff`, from the commit `HEAD` is at now ([`way`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Way {
    /// Files git creates (`A`) where something of the person's is already,
    /// or would be on the way to them (a file or a link where a folder
    /// goes): files that are not tracked, ignored ones included. What the
    /// same command removes is not in the way (a tracked file that becomes
    /// a folder, a folder that becomes a file, a name whose case alone
    /// changes). A name acm cannot join as a plain relative path is in the
    /// way too (nothing is left unchecked).
    pub(crate) in_the_way: Vec<String>,
    /// Folders on the way to a file git writes, creates or deletes that are
    /// links or junctions (relative, with `/`): git would follow them and
    /// write outside the working tree.
    pub(crate) links: Vec<String>,
}

/// `top` joined with the repository path `rel`, part by part: `None` for a
/// name that is not a plain relative path here (an empty part, `.` or
/// `..`, `\`, `:`, NUL) or would leave `top`. Unlike
/// [`names::join_checked`], it takes any other name git keeps (a `~` and a
/// digit, a character the screen does not show): such files exist.
fn plain_join(top: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = top.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':', '\0']) {
            return None;
        }
        out.push(part);
    }
    names::inside(top, &out).then_some(out)
}

/// What a path is on the disk, without following a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnDisk {
    Missing,
    Dir,
    File,
    /// A symbolic link or a junction.
    Link,
}

fn on_disk(p: &Path) -> OnDisk {
    match std::fs::symlink_metadata(p) {
        Err(_) => OnDisk::Missing,
        Ok(m) if m.file_type().is_symlink() => OnDisk::Link,
        Ok(m) if m.is_dir() => OnDisk::Dir,
        Ok(_) => OnDisk::File,
    }
}

/// Entries of a folder [`only_deleted`] looks at, at most (beyond, the
/// folder counts as in the way).
const MAX_WALK: usize = 10_000;

/// `true` when every file under the folder `dir` (`rel` in the
/// repository) is one the command deletes (`deleted`, lower case) and none
/// is a link: the folder git replaces with a file holds nothing of the
/// person's.
fn only_deleted(dir: &Path, rel: &str, deleted: &BTreeSet<String>) -> bool {
    let mut todo = vec![(dir.to_path_buf(), rel.to_string())];
    let mut seen = 0usize;
    while let Some((d, r)) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            return false;
        };
        for e in entries {
            let Ok(e) = e else {
                return false;
            };
            seen += 1;
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                return false;
            };
            if seen > MAX_WALK {
                return false;
            }
            let child = format!("{r}/{name}");
            match on_disk(&e.path()) {
                OnDisk::Dir => todo.push((e.path(), child)),
                OnDisk::File if deleted.contains(&child.to_lowercase()) => {}
                _ => return false,
            }
        }
    }
    true
}

/// What stands in the working tree `top` where the command of `diff`
/// writes (see [`Way`]). Read from the disk as it is now, without git.
/// Names are compared without case, as Windows does.
pub(crate) fn way(top: &Path, diff: &[DiffEntry]) -> Way {
    let deleted: BTreeSet<String> = diff
        .iter()
        .filter(|d| d.status == 'D')
        .map(|d| d.path.to_lowercase())
        .collect();
    let mut seen: std::collections::HashMap<String, OnDisk> = std::collections::HashMap::new();
    let mut kind_of =
        |rel: &str, p: &Path| *seen.entry(rel.to_lowercase()).or_insert_with(|| on_disk(p));
    let mut in_the_way: Vec<String> = Vec::new();
    let mut links: BTreeSet<String> = BTreeSet::new();
    for d in diff {
        let adds = d.status == 'A';
        let Some(p) = plain_join(top, &d.path) else {
            if adds {
                in_the_way.push(line(&d.path, MAX_LINE));
            }
            continue;
        };
        // The folders on the way, from the toplevel down.
        let parts: Vec<&str> = d.path.split('/').collect();
        let mut blocked = false;
        for i in 1..parts.len() {
            let rel = parts[..i].join("/");
            let Some(dir) = plain_join(top, &rel) else {
                break;
            };
            match kind_of(&rel, &dir) {
                OnDisk::Missing => break,
                OnDisk::Dir => {}
                OnDisk::Link => {
                    links.insert(line(&rel, MAX_LINE));
                    break;
                }
                // A file where a folder goes: in the way, unless the same
                // command deletes it (a tracked file becomes a folder).
                OnDisk::File => {
                    blocked |= adds && !deleted.contains(&rel.to_lowercase());
                    break;
                }
            }
        }
        if adds && !blocked {
            blocked = match kind_of(&d.path, &p) {
                OnDisk::Missing => false,
                OnDisk::Link => true,
                // A tracked folder that becomes a file: only the files the
                // command deletes may be in it.
                OnDisk::Dir => !only_deleted(&p, &d.path, &deleted),
                // The tracked file the command deletes, found under
                // another case (a name whose case alone changes).
                OnDisk::File => !deleted.contains(&d.path.to_lowercase()),
            };
        }
        if blocked {
            in_the_way.push(line(&d.path, MAX_LINE));
        }
    }
    Way {
        in_the_way,
        links: links.into_iter().collect(),
    }
}

/// Names at the commit `to` that differ only in case, in the folders that
/// get the files the update adds (each folder on the way listed with
/// `ls-tree`, in as many runs as a command line needs): on Windows they
/// are one file, and git would write one over the other while it reports
/// the update done. `None` when there are none.
pub(crate) fn case_collision(
    git: &Git<'_>,
    to: &str,
    diff: &[DiffEntry],
    limits: GitLimits,
) -> Result<Option<(String, String)>, UpdateError> {
    let mut dirs: BTreeSet<String> = BTreeSet::new();
    for d in diff.iter().filter(|d| d.status == 'A') {
        let parts: Vec<&str> = d.path.split('/').collect();
        for i in 1..parts.len() {
            dirs.insert(format!("{}/", parts[..i].join("/")));
        }
    }
    if !diff.iter().any(|d| d.status == 'A') {
        return Ok(None);
    }
    let head = ["ls-tree", "-z", "--name-only", to];
    // The toplevel itself, then the folders on the way.
    let mut listed: Vec<String> = Vec::new();
    let out = git.ok("ls-tree", &head, limits.local).map_err(refused)?;
    listed.extend(
        out.split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_string),
    );
    let dirs: Vec<&str> = dirs.iter().map(String::as_str).collect();
    let mut with_sep: Vec<&str> = head.to_vec();
    with_sep.push("--");
    let Some(groups) = chunks(&dirs, git.line_len(&with_sep), limits.command_line) else {
        return Err(UpdateError::refused(
            UpdateCode::TooLarge,
            git_plan::path_too_long(),
        ));
    };
    for group in groups {
        let mut args = with_sep.clone();
        args.extend(group.iter().copied());
        let out = git.ok("ls-tree", &args, limits.local).map_err(refused)?;
        listed.extend(
            out.split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_string),
        );
    }
    let mut by_fold: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for p in listed {
        match by_fold.get(&p.to_lowercase()) {
            Some(other) if *other != p => return Ok(Some((other.clone(), p))),
            Some(_) => {}
            None => {
                by_fold.insert(p.to_lowercase(), p);
            }
        }
    }
    Ok(None)
}

/// `<sha> NUL <subject> NUL`, repeated (`log -z --format=%H%x00%s`).
fn parse_log(out: &str) -> Option<Vec<CommitInfo>> {
    let fields: Vec<&str> = out.split('\0').collect();
    let mut v = Vec::new();
    let mut i = 0;
    while i < fields.len() {
        let sha = fields[i];
        if sha.is_empty() && i + 1 >= fields.len() {
            break;
        }
        let subject = fields.get(i + 1)?;
        if !valid_sha(sha) {
            return None;
        }
        v.push(CommitInfo {
            sha: short(sha),
            subject: line(subject, MAX_LINE),
        });
        i += 2;
    }
    Some(v)
}

/// `<path> NUL filter NUL <value> NUL`, repeated (`check-attr -z`).
fn parse_check_attr(out: &str) -> Option<Vec<(String, String)>> {
    let fields: Vec<&str> = out.split('\0').filter(|f| !f.is_empty()).collect();
    if !fields.len().is_multiple_of(3) {
        return None;
    }
    fields
        .chunks(3)
        .map(|c| (c[1] == "filter").then(|| (c[0].to_string(), c[2].to_string())))
        .collect()
}

/// The paths in groups whose command lines stay within `max_line`
/// characters, `base` being the rest of the line. `None` when one path
/// alone would not fit (or the rest does not).
fn chunks<'a>(paths: &[&'a str], base: usize, max_line: usize) -> Option<Vec<Vec<&'a str>>> {
    let room = max_line.checked_sub(base)?;
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut used = 0;
    for p in paths {
        let n = arg_len(p);
        if n > room {
            return None;
        }
        if used + n > room {
            out.push(std::mem::take(&mut cur));
            used = 0;
        }
        cur.push(p);
        used += n;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Some(out)
}

/// `true` for a file that can run (by its extension or its mode).
fn runnable(path: &str, mode: &str) -> bool {
    mode == "100755"
        || path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .rsplit_once('.')
            .is_some_and(|(_, ext)| {
                super::lock::EXEC_EXT
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(ext))
            })
}

/// An asset acm lists in a working tree: its folders relative to the
/// toplevel (lower case, `/`).
struct Listed<'a> {
    asset: &'a Asset,
    folders: Vec<String>,
}

impl Listed<'_> {
    /// The file `path` of the repository is in one of its folders.
    fn holds(&self, path: &str) -> bool {
        let p = path.to_lowercase();
        self.folders.iter().any(|f| {
            p.strip_prefix(f.as_str())
                .is_some_and(|r| r.starts_with('/'))
        })
    }
}

/// The folders of `a` (resolved through links) relative to `top`, lower
/// case with `/`: `None` when one is not inside it.
fn folders_in(a: &Asset, top: &Path) -> Option<Vec<String>> {
    let Origin::Files { seen, .. } = &a.origin else {
        return None;
    };
    let top_parts = names::parts(top);
    let mut out: Vec<String> = Vec::new();
    for (_, p) in seen {
        let real = crate::safefs::real_path(p)?;
        if !names::inside(top, &real) {
            return None;
        }
        let rel = names::parts(&real)[top_parts.len()..].join("/");
        if !out.contains(&rel) {
            out.push(rel);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The assets acm lists in the working tree `top` (the one the plan is
/// about first).
fn listed<'a>(scan: &'a AssetsResponse, asset: &'a Asset, top: &Path) -> Vec<Listed<'a>> {
    let mut v: Vec<Listed> = Vec::new();
    let others = scan.assets.iter().filter(|a| a.id != asset.id);
    for a in std::iter::once(asset).chain(others) {
        if !a
            .upd
            .git
            .as_ref()
            .is_some_and(|g| names::same(&g.toplevel, top))
        {
            continue;
        }
        if let Some(folders) = folders_in(a, top) {
            v.push(Listed { asset: a, folders });
        }
    }
    v
}

/// The plan's refusal for a failed git command (logged).
fn refused(f: Failed) -> UpdateError {
    log::info!("git の更新を計画しませんでした({})", f.logged());
    if f.step == NO_HOOKS_STEP {
        return UpdateError::refused(f.code, git_plan::no_hooks_folder());
    }
    let code = if f.cut { UpdateCode::TooLarge } else { f.code };
    UpdateError::refused(
        code,
        git_plan::refused(code).unwrap_or_else(|| code_text(code)),
    )
}

/// The refusal of an update that brings two names that differ only in
/// case (`a` and `b`).
fn case_refusal(a: &str, b: &str) -> UpdateError {
    log::info!("git の更新を計画しませんでした(大文字と小文字だけが違う名前)");
    UpdateError::Refused {
        code: UpdateCode::NotUpdatable,
        lines: vec![git_plan::case_only(&line(a, MAX_LINE), &line(b, MAX_LINE))],
        paths: vec![line(a, MAX_LINE), line(b, MAX_LINE)],
    }
}

/// The refusal of a command whose files lie behind links or junctions in
/// the working tree (`links`, the folders).
fn links_refusal(links: &[String]) -> UpdateError {
    log::info!(
        "git の更新を計画しませんでした(リンクのフォルダーが {} 件)",
        links.len()
    );
    UpdateError::Refused {
        code: UpdateCode::NotUpdatable,
        lines: vec![git_plan::through_links()],
        paths: links.iter().take(MAX_FOLDER_PATHS).cloned().collect(),
    }
}

/// A refusal for `code` naming `paths` (cut to one line each).
fn refused_paths(code: UpdateCode, paths: &[String]) -> UpdateError {
    log::info!(
        "git の更新を計画しませんでした({}、{} 件)",
        code.as_str(),
        paths.len()
    );
    UpdateError::Refused {
        code,
        lines: vec![git_plan::refused(code).unwrap_or_else(|| code_text(code))],
        paths: paths
            .iter()
            .take(MAX_FOLDER_PATHS)
            .map(|p| line(p, MAX_LINE))
            .collect(),
    }
}

/// The `~` form of `p`, user folders masked.
pub(crate) fn shown(paths: &Paths, p: &Path) -> String {
    mask_user_dirs(&Display::new(paths.home()).path(p))
}

/// "The working tree `top` may be left partway" (a command acm stopped).
pub fn left_partway(paths: &Paths, top: &Path) -> Text {
    git_plan::left_partway(&shown(paths, top))
}

/// A plan that fast-forwards the working tree of `asset` (see the module
/// docs). Starts git and asks the remote: blocking.
pub fn plan(ctx: &CheckCtx<'_>, scan: &AssetsResponse, asset: &Asset) -> Result<Plan, UpdateError> {
    plan_with(ctx, scan, asset, GitLimits::default(), &|| {})
}

/// [`plan`] with other limits, calling `after_ls_remote` once the remote
/// told its commit and before git fetches (tests).
pub fn plan_with(
    ctx: &CheckCtx<'_>,
    scan: &AssetsResponse,
    asset: &Asset,
    limits: GitLimits,
    after_ls_remote: &dyn Fn(),
) -> Result<Plan, UpdateError> {
    let paths = ctx.paths;
    let Some(facts) = asset.upd.git.as_ref() else {
        return Err(UpdateError::not_updatable(git_plan::not_in_tree()));
    };
    if let Some(why) = unchecked_tree(facts, &paths.git_search_ceilings()) {
        return Err(UpdateError::not_updatable(why.text()));
    }
    let top = facts.toplevel.as_path();
    if top.to_str().is_none() {
        return Err(UpdateError::not_updatable(
            crate::text::update::reason::git_path_not_unicode(),
        ));
    }
    if let Some(held) = super::method::toplevel_holds(paths, top) {
        return Err(UpdateError::not_updatable(git_plan::toplevel_holds(&held)));
    }
    let listed = listed(scan, asset, top);
    if !listed.first().is_some_and(|l| l.asset.id == asset.id) {
        return Err(UpdateError::not_updatable(git_plan::not_in_tree()));
    }
    let (search, spec) = resolve(paths).map_err(|c| UpdateError::refused(c, code_text(c)))?;
    let hooks = no_hooks(paths).map_err(refused)?;
    let env = tree_env(&paths.git_env(GitPhase::Read), top);
    let git = Git {
        spec: &spec,
        search: &search,
        env: &env,
        top,
        hooks: &hooks,
        max: limits.output,
    };
    version_ok(&git, limits).map_err(refused)?;

    // 1. The tree as a check reads it, and what stops an update.
    let h = read_head(&git, top, &facts.git_dir, limits).map_err(refused)?;
    let Some(branch) = h.branch.clone() else {
        return Err(refused(Failed::new(UpdateCode::GitDetached, "detached")));
    };
    if h.locked {
        return Err(refused(Failed::new(UpdateCode::GitLocked, "index-lock")));
    }
    if !h.changed.is_empty() {
        return Err(refused_paths(UpdateCode::GitDirty, &h.changed));
    }
    if !valid_branch(&branch) {
        return Err(refused(Failed::new(UpdateCode::GitFailed, "branch-name")));
    }
    let up = read_upstream(&git, &branch, limits).map_err(refused)?;
    let from = h.head;

    // 2. The remote's commit, then its objects only.
    let to = remote_tip(&git, &up, limits).map_err(refused)?;
    if to == from {
        return Err(UpdateError::not_updatable(
            crate::text::update::already_latest(),
        ));
    }
    after_ls_remote();
    // No bundle list either (`fetch.bundleURI` would download from
    // another host first and write `refs/bundles/*`, measured with Git
    // 2.53).
    let mut fetch = vec![
        "-c",
        "fetch.bundleURI=",
        "fetch",
        "--refmap=",
        "--no-tags",
        "--no-recurse-submodules",
        "--no-write-fetch-head",
        "--no-auto-maintenance",
    ];
    if up.local {
        fetch.push("--upload-pack=git-upload-pack");
    }
    fetch.extend([up.remote.as_str(), up.remote_ref.as_str()]);
    git.ok("fetch", &fetch, limits.fetch).map_err(refused)?;
    log::info!("git が新しいコミットのオブジェクトだけを取得しました(ref は書いていません)");

    // 3. The commit is here, and a fast-forward reaches it.
    if !has_commit(&git, &to, limits).map_err(refused)? {
        return Err(refused(Failed::new(UpdateCode::RemoteMoved, "cat-file")));
    }
    if !is_ancestor(&git, &from, &to, limits).map_err(refused)? {
        // The remote's commit is behind `HEAD`: nothing to fast-forward.
        let code = if is_ancestor(&git, &to, &from, limits).map_err(refused)? {
            UpdateCode::GitAhead
        } else {
            UpdateCode::GitDiverged
        };
        return Err(refused(Failed::new(code, "merge-base")));
    }

    // 4. What the fast-forward brings.
    let range = format!("{from}..{to}");
    let count = git
        .ok("rev-list", &["rev-list", "--count", &range], limits.local)
        .map_err(refused)?;
    let count: u32 = count
        .trim()
        .parse()
        .map_err(|_| refused(Failed::new(UpdateCode::GitFailed, "rev-list-output")))?;
    let max = MAX_COMMITS.to_string();
    let out = git
        .ok(
            "log",
            &[
                "log",
                "-z",
                "--no-show-signature",
                "--format=%H%x00%s",
                "-n",
                &max,
                &range,
            ],
            limits.local,
        )
        .map_err(refused)?;
    let list =
        parse_log(&out).ok_or_else(|| refused(Failed::new(UpdateCode::GitFailed, "log-output")))?;
    let diff = diff(&git, &from, &to, limits).map_err(refused)?;
    // A name acm could not read as it is would be passed back to git wrong.
    if diff.iter().any(|d| d.path.contains('\u{FFFD}')) {
        return Err(UpdateError::not_updatable(git_plan::name_not_unicode()));
    }
    let gitlinks: Vec<String> = diff
        .iter()
        .filter(|d| d.src_mode == "160000" || d.dst_mode == "160000")
        .map(|d| d.path.clone())
        .collect();
    if !gitlinks.is_empty() {
        return Err(refused_paths(UpdateCode::GitGitlink, &gitlinks));
    }
    let links: Vec<String> = diff
        .iter()
        .filter(|d| d.dst_mode == "120000")
        .map(|d| d.path.clone())
        .collect();
    if !links.is_empty() {
        return Err(refused_paths(UpdateCode::GitSymlink, &links));
    }
    let (lfs, filtered) = filters(&git, &to, &diff, limits)?;
    if !lfs.is_empty() {
        return Err(refused_paths(UpdateCode::GitLfs, &lfs));
    }
    if !filtered.is_empty() {
        return Err(refused_paths(UpdateCode::GitFilter, &filtered));
    }
    if let Some((a, b)) = case_collision(&git, &to, &diff, limits)? {
        return Err(case_refusal(&a, &b));
    }
    let way = way(top, &diff);
    if !way.links.is_empty() {
        return Err(links_refusal(&way.links));
    }
    let config = disclosed_with(&git, limits).map_err(refused)?;
    let hooks = hooks_present(&git, paths.home(), top, &facts.git_dir, limits).map_err(refused)?;
    let mut cautions = vec![
        git_plan::rewrites_link_target(&shown(paths, top)),
        git_plan::fetched(),
    ];
    cautions.extend(skill_cautions(
        &git, paths, top, &listed, &diff, &from, &to, limits,
    )?);

    // 5. Files and settings the person should know of.
    let mut executables: Vec<String> = Vec::new();
    let (mut gains, mut loses) = (Vec::new(), Vec::new());
    for d in &diff {
        let name = line(&d.path, MAX_LINE);
        if d.status != 'D' && runnable(&d.path, &d.dst_mode) {
            executables.push(name.clone());
        }
        match (d.src_mode.as_str(), d.dst_mode.as_str()) {
            ("100644", "100755") => gains.push(name.clone()),
            ("100755", "100644") => loses.push(name),
            _ => {}
        }
    }
    if !way.in_the_way.is_empty() {
        cautions.push(git_plan::untracked_in_the_way(&git_plan::names(
            &way.in_the_way,
        )));
    }
    if !gains.is_empty() {
        cautions.push(git_plan::gains_exec(&git_plan::names(&gains)));
    }
    if !loses.is_empty() {
        cautions.push(git_plan::loses_exec(&git_plan::names(&loses)));
    }
    if executables.len() > MAX_FOLDER_PATHS {
        cautions.push(git_plan::more_executables(
            executables.len() - MAX_FOLDER_PATHS,
        ));
        executables.truncate(MAX_FOLDER_PATHS);
    }
    if !hooks.is_empty() {
        cautions.push(git_plan::hooks(&git_plan::names(&hooks)));
    }
    if !config.is_empty() {
        let named: Vec<String> = config
            .iter()
            .map(|c| format!("{} ({})", c.name, c.scope))
            .collect();
        cautions.push(git_plan::config(&git_plan::names(&named)));
    }

    // 6. Who it reaches: the listed assets whose files change (the one
    // asked for always), and the files outside them.
    let affected: Vec<&Listed> = listed
        .iter()
        .enumerate()
        .filter(|(i, l)| *i == 0 || diff.iter().any(|d| l.holds(&d.path)))
        .map(|(_, l)| l)
        .collect();
    let other_files = diff
        .iter()
        .filter(|d| !listed.iter().any(|l| l.holds(&d.path)))
        .count();
    let mut readers: Vec<HarnessId> = affected
        .iter()
        .flat_map(|l| l.asset.readers.iter().map(|r| r.harness))
        .collect();
    readers.sort();
    readers.dedup();
    let count_of = |pick: &dyn Fn(char) -> bool| {
        u32::try_from(diff.iter().filter(|d| pick(d.status)).count()).unwrap_or(u32::MAX)
    };
    let added = count_of(&|s| s == 'A');
    let removed = count_of(&|s| s == 'D');
    // Modified, or changed in type (`M`, `T`).
    let modified = count_of(&|s| s != 'A' && s != 'D');
    let origin = asset
        .update_info
        .as_ref()
        .and_then(|i| i.origin.clone())
        .or_else(|| up.host.clone())
        .unwrap_or_else(|| up.remote.clone());
    // A remote on a share is reached over the network too.
    let network = if up.local && up.host.is_none() {
        Vec::new()
    } else {
        vec![NetworkUse {
            host: up.host.clone().unwrap_or_else(|| up.remote.clone()),
            what: git_plan::fetched_what(),
            count: None,
        }]
    };
    let subject = UpdateSubject {
        asset_name: asset.name.clone(),
        method: UpdateMethod::Git,
        from: short(&from),
        to: short(&to),
        origin: origin.clone(),
        lock: None,
        git: Some(GitUndo {
            toplevel: top.to_path_buf(),
            git_dir: facts.git_dir.clone(),
            branch: branch.clone(),
            remote: up.remote.clone(),
            host: up.host.clone().unwrap_or_default(),
            from: from.clone(),
            to: to.clone(),
        }),
        created_dirs: Vec::new(),
        dir_roots: Vec::new(),
        assets: affected.iter().map(|l| l.asset.id.clone()).collect(),
    };
    let info = UpdatePlanInfo {
        method: UpdateMethod::Git,
        asset_id: asset.id.clone(),
        asset_name: asset.name.clone(),
        from: short(&from),
        to: short(&to),
        origin,
        readers,
        restart: false,
        undo: UndoScope::Git,
        folder: None,
        commits: Some(Commits { count, list }),
        network,
        cautions,
        // The others (by id; the screen names them from its list).
        affected_assets: affected
            .iter()
            .filter(|l| l.asset.id != asset.id)
            .map(|l| l.asset.id.clone())
            .collect(),
        other_files: Some(u32::try_from(other_files).unwrap_or(u32::MAX)),
        git: Some(GitPlanInfo {
            toplevel: top.to_path_buf(),
            branch: branch.clone(),
            remote: up.remote.clone(),
            host: up.host.clone(),
            added,
            modified,
            removed,
            files: diff
                .iter()
                .take(MAX_FOLDER_PATHS)
                .map(|d| (line(&d.path, MAX_LINE), d.action()))
                .collect(),
            executables,
            config,
            hooks,
        }),
        plugin: None,
    };
    let expect = Expect::GitFastForward {
        toplevel: top.to_path_buf(),
        branch,
        from: from.clone(),
        to: to.clone(),
    };
    let cmd = command(paths, expect, &asset.id)?;
    let plan = Plan::new(
        PlanKind::Update,
        subject.title(),
        Some(asset.id.clone()),
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject))
    .with_commands(vec![cmd])
    .with_update(info);
    log::info!(
        "git の更新を計画しました({} → {}、コミット {} 件、ファイル {} 件)",
        short(&from),
        short(&to),
        count,
        diff.len()
    );
    Ok(plan)
}

/// The `filter` attribute at `to` of every file the update writes:
/// those with `lfs`, and those with any other filter. The paths go in as
/// many runs as a Windows command line needs; one that does not fit on a
/// line of its own refuses the plan.
pub(crate) fn filters(
    git: &Git<'_>,
    to: &str,
    diff: &[DiffEntry],
    limits: GitLimits,
) -> Result<(Vec<String>, Vec<String>), UpdateError> {
    let written: Vec<&str> = diff
        .iter()
        .filter(|d| d.status != 'D')
        .map(|d| d.path.as_str())
        .collect();
    let source = format!("--source={to}");
    let head = ["check-attr", "-z", source.as_str(), "filter", "--"];
    let Some(groups) = chunks(&written, git.line_len(&head), limits.command_line) else {
        log::info!("check-attr に渡すパスがコマンドラインの上限を超えます");
        return Err(UpdateError::refused(
            UpdateCode::TooLarge,
            git_plan::path_too_long(),
        ));
    };
    log::debug!(
        "check-attr を {} 回に分けて実行します({} 件のパス)",
        groups.len(),
        written.len()
    );
    let (mut lfs, mut other) = (Vec::new(), Vec::new());
    for group in groups {
        let mut args: Vec<&str> = head.to_vec();
        args.extend(group.iter().copied());
        let out = git.ok("check-attr", &args, limits.local).map_err(refused)?;
        let attrs = parse_check_attr(&out)
            .filter(|a| a.len() == group.len())
            .ok_or_else(|| refused(Failed::new(UpdateCode::GitFailed, "check-attr-output")))?;
        for (path, value) in attrs {
            match value.as_str() {
                "unspecified" | "unset" => {}
                "lfs" => lfs.push(path),
                _ => other.push(path),
            }
        }
    }
    Ok((lfs, other))
}

/// The hooks of the repository by name (the files of its hooks folder that
/// are not `*.sample`): the folder `core.hooksPath` names outside acm's own
/// `-c` (relative to the toplevel, `~/` the home), else `.git/hooks`.
fn hooks_present(
    git: &Git<'_>,
    home: &Path,
    top: &Path,
    git_dir: &Path,
    limits: GitLimits,
) -> Result<Vec<String>, Failed> {
    let out = git.run(
        "config",
        &[
            "config",
            "-z",
            "--show-scope",
            "--get-all",
            "core.hookspath",
        ],
        limits.local,
    )?;
    if !matches!(out.code, Some(0) | Some(1)) {
        return Err(Failed::from_output("config", &out));
    }
    let configured = scope_pairs(&out.stdout)
        .into_iter()
        .filter(|(scope, v)| *scope != "command" && !v.is_empty())
        .map(|(_, v)| v.to_string())
        .next_back();
    let dir = match configured {
        Some(v) => match v.strip_prefix("~/").or_else(|| v.strip_prefix("~\\")) {
            Some(rest) => home.join(rest),
            None if Path::new(&v).is_absolute() => PathBuf::from(v),
            None => top.join(v),
        },
        None => git_dir.join("hooks"),
    };
    let mut found: BTreeSet<String> = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let file = std::fs::symlink_metadata(e.path()).is_ok_and(|m| !m.is_dir());
            if file && !name.ends_with(".sample") {
                found.insert(line(&name, MAX_LINE));
            }
        }
    }
    Ok(found.into_iter().collect())
}

/// The cautions about the listed skills: a `SKILL.md` that gets another
/// name, or goes away.
#[allow(clippy::too_many_arguments)]
fn skill_cautions(
    git: &Git<'_>,
    paths: &Paths,
    top: &Path,
    listed: &[Listed<'_>],
    diff: &[DiffEntry],
    from: &str,
    to: &str,
    limits: GitLimits,
) -> Result<Vec<Text>, UpdateError> {
    let is_skill_file = |d: &DiffEntry| {
        listed.iter().any(|l| {
            l.folders
                .iter()
                .any(|f| d.path.to_lowercase() == format!("{f}/skill.md"))
        })
    };
    let mut out = Vec::new();
    for d in diff
        .iter()
        .filter(|d| is_skill_file(d))
        .take(MAX_SKILL_FILES)
    {
        let p = shown(paths, &top.join(&d.path));
        match d.status {
            'D' => out.push(git_plan::removes_skill(&p)),
            'M' | 'T' => {
                let old = skill_name(git, from, &d.path, limits)?;
                let new = skill_name(git, to, &d.path, limits)?;
                if let (Some(old), Some(new)) = (old, new)
                    && old != new
                {
                    out.push(git_plan::renamed(&p, &old, &new));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The `name` in the frontmatter of `path` at `commit`.
fn skill_name(
    git: &Git<'_>,
    commit: &str,
    path: &str,
    limits: GitLimits,
) -> Result<Option<String>, UpdateError> {
    let object = format!("{commit}:{path}");
    let out = git
        .ok("cat-file", &["cat-file", "blob", &object], limits.local)
        .map_err(refused)?;
    Ok(match frontmatter::parse(&out) {
        Parsed::Ok(f) | Parsed::Invalid(f) => f.name.map(|n| n.trim().to_string()),
        Parsed::Missing => None,
    })
}

// ---- the command, right before and after it --------------------------------------------

/// The parts of a git command's expectation (`None` for another kind).
struct GitExpect<'a> {
    toplevel: &'a Path,
    branch: &'a str,
    from: &'a str,
    to: &'a str,
    /// A fast-forward (else `reset --keep`).
    forward: bool,
}

fn git_expect(e: &Expect) -> Option<GitExpect<'_>> {
    match e {
        Expect::GitFastForward {
            toplevel,
            branch,
            from,
            to,
        } => Some(GitExpect {
            toplevel,
            branch,
            from,
            to,
            forward: true,
        }),
        Expect::GitResetKeep {
            toplevel,
            branch,
            from,
            to,
        } => Some(GitExpect {
            toplevel,
            branch,
            from,
            to,
            forward: false,
        }),
        _ => None,
    }
}

/// An expectation acm does not make (a broken plan or record).
fn broken() -> WriteError {
    WriteError::Unsupported(git_plan::not_a_plan_of_acm())
}

/// The checked parts of a git command's expectation.
fn checked(e: &Expect) -> Result<GitExpect<'_>, WriteError> {
    let g = git_expect(e).ok_or_else(broken)?;
    let ok = valid_sha(g.from)
        && valid_sha(g.to)
        && g.from != g.to
        && valid_branch(g.branch)
        && g.toplevel.is_absolute()
        && g.toplevel.to_str().is_some();
    if ok { Ok(g) } else { Err(broken()) }
}

/// The refusal of a git command that cannot be started because acm's
/// folder without hooks is not an empty folder of its own.
fn no_hooks_refused(paths: &Paths) -> Result<PathBuf, WriteError> {
    no_hooks(paths).map_err(|f| WriteError::Refused {
        code: f.code.as_str(),
        reason: git_plan::no_hooks_folder(),
        paths: Vec::new(),
    })
}

/// The command of a git update (`expect`: [`Expect::GitFastForward`]) or
/// of its undo ([`Expect::GitResetKeep`]), resolved now, run in the
/// toplevel: `git <safe settings> -c merge.autoStash=false -c
/// branch.<branch>.mergeOptions= merge --ff-only --no-overwrite-ignore
/// --no-edit --no-stat <to>` (the branch's own merge options, such as
/// `--squash`, would change what the merge does) or `git <safe settings>
/// reset --keep <to>`. The toplevel is its folder (shown in the `~` form),
/// not an argument, so the command reads the same on screen as it runs.
pub fn command(paths: &Paths, expect: Expect, asset_id: &str) -> Result<CliCommand, WriteError> {
    let g = checked(&expect)?;
    let hooks = no_hooks_refused(paths)?;
    let mut args: Vec<String> = cli::git_config_args(&hooks);
    if g.forward {
        args.extend([
            "-c".to_string(),
            "merge.autoStash=false".to_string(),
            "-c".to_string(),
            format!("branch.{}.mergeOptions=", g.branch),
            "merge".to_string(),
            "--ff-only".to_string(),
            "--no-overwrite-ignore".to_string(),
            "--no-edit".to_string(),
            "--no-stat".to_string(),
        ]);
    } else {
        args.extend(["reset".to_string(), "--keep".to_string()]);
    }
    args.push(g.to.to_string());
    let search = paths.cli_search();
    let spec = cli::resolve_in("git", &search).map_err(|e| WriteError::CliStart {
        code: RunError::Resolve(e.clone()).code(),
        reason: e.text(paths),
    })?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    let cwd = PathBuf::from(strip_verbatim(&g.toplevel.to_string_lossy()));
    let timeout = if g.forward {
        MERGE_TIMEOUT
    } else {
        RESET_TIMEOUT
    };
    Ok(CliCommand {
        harness: None,
        program: "git".into(),
        args,
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: asset_id.to_string(),
        cwd_shown: Some(shown(paths, g.toplevel)),
        cwd: Some(cwd),
        expect,
        timeout: Some(timeout),
    })
}

/// git resolved to read the working tree of a command, right before and
/// after it runs, or of a backup to restore (for reading: no optional
/// locks, nowhere above the tree).
pub(crate) struct Reading {
    search: cli::SearchEnv,
    spec: LaunchSpec,
    env: ChildEnv,
    /// acm's empty folder git looks for hooks in.
    hooks: PathBuf,
    /// The tree in the `~` form.
    shown: String,
}

impl Reading {
    pub(crate) fn new(paths: &Paths, top: &Path) -> Result<Self, WriteError> {
        let search = paths.cli_search();
        let spec = cli::resolve_in("git", &search).map_err(|e| WriteError::CliStart {
            code: RunError::Resolve(e.clone()).code(),
            reason: e.text(paths),
        })?;
        Ok(Reading {
            search,
            spec,
            env: tree_env(&paths.git_env(GitPhase::Read), top),
            hooks: no_hooks_refused(paths)?,
            shown: shown(paths, top),
        })
    }

    pub(crate) fn git<'a>(&'a self, top: &'a Path) -> Git<'a> {
        Git {
            spec: &self.spec,
            search: &self.search,
            env: &self.env,
            top,
            hooks: &self.hooks,
            max: GitLimits::default().output,
        }
    }

    /// A read that failed: nothing was run (logged).
    pub(crate) fn failed(&self, f: Failed) -> WriteError {
        log::warn!("git の作業ツリーを読めませんでした({})", f.logged());
        if f.step == NO_HOOKS_STEP {
            return WriteError::Refused {
                code: f.code.as_str(),
                reason: git_plan::no_hooks_folder(),
                paths: Vec::new(),
            };
        }
        WriteError::CliStart {
            code: f.code.as_str(),
            reason: git_plan::unreadable(&self.shown),
        }
    }

    /// `HEAD`, the branch and the changed tracked files of `top`, as a
    /// check reads them; `stale` when `top` has no `.git` folder any more.
    pub(crate) fn head(&self, top: &Path) -> Result<Head, WriteError> {
        let dot_git = top.join(".git");
        if !dot_git.is_dir() || is_link(&dot_git) {
            return Err(WriteError::Stale(self.shown.clone()));
        }
        read_head(&self.git(top), top, &dot_git, GitLimits::default()).map_err(|f| self.failed(f))
    }
}

/// Right before the merge (or the reset): the command looks for hooks in
/// acm's empty folder only, the working tree holds no folder of acm or of
/// a harness, `HEAD` is the plan's starting commit on the same branch,
/// nothing else holds `.git/index.lock`, the commit it moves to is here,
/// for a fast-forward the tracked files are clean, no folder on the way to
/// a file it writes is a link or a junction, and for a reset nothing is
/// where it puts a file (`--keep` would overwrite an ignored one).
/// Otherwise `stale` (or the refusal's code) and nothing is run.
pub fn precheck(paths: &Paths, cmd: &CliCommand) -> Result<GitBefore, WriteError> {
    let g = checked(&cmd.expect)?;
    let r = Reading::new(paths, g.toplevel)?;
    // The command's own hooks folder is the one acm checked.
    let hooks_off = cli::git_hooks_off(&r.hooks);
    if !cmd
        .args
        .windows(2)
        .any(|w| w[0] == "-c" && w[1] == hooks_off)
    {
        return Err(broken());
    }
    if let Some(held) = super::method::toplevel_holds(paths, g.toplevel) {
        return Err(WriteError::Refused {
            code: if g.forward {
                UpdateCode::NotUpdatable.as_str()
            } else {
                UpdateCode::NotRestorable.as_str()
            },
            reason: if g.forward {
                git_plan::toplevel_holds(&held)
            } else {
                git_restore::toplevel_holds(&held)
            },
            paths: Vec::new(),
        });
    }
    let h = r.head(g.toplevel)?;
    if h.head != g.from || h.branch.as_deref() != Some(g.branch) {
        log::info!("git の作業ツリーが計画の後に変わりました(HEAD か枝)");
        return Err(WriteError::Stale(r.shown));
    }
    if h.locked {
        log::info!("ほかの git が作業中です(.git/index.lock があります)");
        return Err(WriteError::Refused {
            code: UpdateCode::GitLocked.as_str(),
            reason: if g.forward {
                code_text(UpdateCode::GitLocked)
            } else {
                git_restore::locked()
            },
            paths: Vec::new(),
        });
    }
    if g.forward && !h.changed.is_empty() {
        log::info!(
            "追跡しているファイルに、計画の後の変更が {} 件あります",
            h.changed.len()
        );
        return Err(WriteError::Stale(r.shown));
    }
    let git = r.git(g.toplevel);
    let limits = GitLimits::default();
    if !has_commit(&git, g.to, limits).map_err(|f| r.failed(f))? {
        log::info!("計画の後に、移る先のコミットが見つからなくなりました");
        return Err(WriteError::Stale(r.shown));
    }
    let files = diff(&git, g.from, g.to, limits).map_err(|f| r.failed(f))?;
    let way = way(g.toplevel, &files);
    if !way.links.is_empty() {
        log::info!(
            "書き換えるファイルへの途中に、リンクのフォルダーが {} 件あります",
            way.links.len()
        );
        return Err(WriteError::Stale(r.shown));
    }
    if !g.forward && !way.in_the_way.is_empty() {
        log::info!(
            "計画の後に、取り消しで戻すファイルの場所に {} 件のファイルが置かれました",
            way.in_the_way.len()
        );
        return Err(WriteError::Stale(r.shown));
    }
    Ok(GitBefore {
        head: h.head,
        changed: h.changed,
    })
}

/// After the merge (or the reset): `HEAD` is the planned commit, on the
/// same branch. A failure is not undone; its error says where `HEAD` is.
/// Changes git shows in tracked files afterwards are a caution only.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    out: &RunOutput,
    before: &GitBefore,
) -> Result<Verified, WriteError> {
    let g = checked(&cmd.expect)?;
    let p = shown(paths, g.toplevel);
    let failed = |reason: Text, code: &'static str| WriteError::Cli {
        code,
        reason,
        output: None,
        dir: String::new(),
    };
    let h = Reading::new(paths, g.toplevel)
        .and_then(|r| r.head(g.toplevel))
        .map_err(|_| failed(git_plan::unreadable(&p), "verify_failed"))?;
    if out.code != Some(0) {
        let code = out.code.unwrap_or(-1);
        let reason = if h.head == before.head {
            // `reset --keep` stops for a change of the person's in a file
            // it changes ("not uptodate"), or for a file of theirs where
            // it puts one ("would be overwritten").
            if !g.forward
                && (out.stderr.contains("not uptodate")
                    || out.stderr.contains("would be overwritten"))
            {
                git_plan::reset_blocked()
            } else if out.stderr.contains("would be overwritten by merge") {
                git_plan::merge_blocked()
            } else {
                git_plan::command_failed_unchanged(code)
            }
        } else {
            git_plan::command_failed_moved(code, &p, &short(&h.head))
        };
        log::warn!(
            "git が失敗しました(終了コード {code}): {}",
            mask_output(&out.stderr)
        );
        return Err(failed(reason, "cli_failed"));
    }
    if h.head != g.to {
        return Err(failed(
            git_plan::head_elsewhere(&p, &short(&h.head), &short(g.to)),
            "verify_failed",
        ));
    }
    if h.branch.as_deref() != Some(g.branch) {
        return Err(failed(
            git_plan::branch_elsewhere(&p, g.branch),
            "verify_failed",
        ));
    }
    let mut notes = Vec::new();
    let new_changes = h
        .changed
        .iter()
        .filter(|c| !before.changed.contains(c))
        .count();
    if new_changes > 0 {
        notes.push(git_plan::dirty_after(new_changes));
    }
    log::info!(
        "git の{}を確かめました({} → {})",
        if g.forward {
            "早送り"
        } else {
            "取り消し"
        },
        short(g.from),
        short(g.to)
    );
    // Where `HEAD` went, for the result's "what changed" (an undo too:
    // from the update's commit back to the one before it).
    Ok(Verified {
        notes,
        outcome: Some(UpdateOutcome {
            kind: OutcomeKind::Updated,
            from: Some(short(g.from)),
            to: Some(short(g.to)),
        }),
    })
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
            r"C:\x\up.git",
            "C:/x/up.git",
            "/srv/up.git",
            "file:///srv/up.git",
            "file://localhost/C:/x",
            r"\\?\C:\x\up.git",
            "../up.git",
            "up.git",
        ] {
            assert!(is_local_url(local), "{local}");
            assert_eq!(remote_host(local), None, "{local}");
        }
        // Read as a path, but on another computer: its server is the host.
        for (share, host) in [
            ("FILE://srv/x", "srv"),
            (r"\\Server\share\up.git", "server"),
            ("//nas/git/up.git", "nas"),
            ("file:////nas/git/up.git", "nas"),
        ] {
            assert!(is_local_url(share), "{share}");
            assert_eq!(remote_host(share).as_deref(), Some(host), "{share}");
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

    /// The formats measured with Git 2.53 (`log`, `diff --raw`,
    /// `check-attr`, each with `-z`).
    #[test]
    fn plan_outputs_are_read() {
        let a = "a".repeat(40);
        let out = format!("{a}\0second body\u{202E} line\0{a}\0first\0");
        let log = parse_log(&out).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].sha, "aaaaaaa");
        assert_eq!(log[0].subject, "second body line");
        assert_eq!(parse_log("").unwrap(), Vec::new());
        assert_eq!(parse_log("HEAD\0x\0"), None);

        let out = ":000000 100644 0000000 ac867a0 A\0.gitattributes\0\
                   :100644 100755 7b3feb2 50d70d1 M\0skills/a/run.sh\0\
                   :160000 000000 7b3feb2 0000000 D\0vendor/x\0";
        let d = parse_diff_raw(out).unwrap();
        assert_eq!(d.len(), 3);
        assert_eq!(
            (d[1].src_mode.as_str(), d[1].dst_mode.as_str(), d[1].status),
            ("100644", "100755", 'M')
        );
        assert_eq!(
            (d[0].action(), d[1].action(), d[2].action()),
            ("create", "edit", "delete")
        );
        assert_eq!(d[2].path, "vendor/x");
        assert_eq!(parse_diff_raw("").unwrap(), Vec::new());
        assert_eq!(parse_diff_raw("garbage\0x\0"), None);
        assert_eq!(parse_diff_raw(":100644 100644 a b M\0"), None);

        let out = "x.bin\0filter\0lfs\0run.sh\0filter\0unspecified\0";
        assert_eq!(
            parse_check_attr(out).unwrap(),
            vec![
                ("x.bin".to_string(), "lfs".to_string()),
                ("run.sh".to_string(), "unspecified".to_string())
            ]
        );
        assert_eq!(parse_check_attr("x\0diff\0set\0"), None);
        assert_eq!(parse_check_attr("x\0filter\0"), None);
    }

    /// The paths of `check-attr` are split so that no command line passes
    /// its limit; one path that cannot fit refuses the plan.
    #[test]
    fn paths_are_split_to_fit_a_command_line() {
        let paths: Vec<String> = (0..10).map(|i| format!("dir/file-{i}.md")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let each = arg_len(refs[0]);
        // Room for three paths per line.
        let groups = chunks(&refs, 100, 100 + each * 3).unwrap();
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|g| g.len() <= 3));
        assert_eq!(groups.concat(), refs);
        // Everything on one line when it fits.
        assert_eq!(chunks(&refs, 100, 100_000).unwrap().len(), 1);
        // A path longer than the room, or no room at all.
        let long = "x/".repeat(60);
        assert_eq!(chunks(&[long.as_str()], 100, 100 + 50), None);
        assert_eq!(chunks(&refs, 200, 100), None);
        assert_eq!(chunks(&[], 10, 20).unwrap(), Vec::<Vec<&str>>::new());
        // Quotes and backslashes count twice; UTF-16 units count.
        assert_eq!(arg_len(r#"a"b\c"#), 5 + 3 + 2);
        assert_eq!(arg_len("日本"), 2 + 3);
        assert_eq!(arg_len("😀"), 2 + 3);
    }

    #[test]
    fn what_can_run() {
        assert!(runnable("a/run.sh", "100644"));
        assert!(runnable("a/RUN.PS1", "100644"));
        assert!(runnable("a/tool", "100755"));
        assert!(!runnable("a/readme.md", "100644"));
        assert!(!runnable("a.sh/readme", "100644"));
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
        assert_eq!(v.note.unwrap().en(), "The remote has 3 new commits");
        let v = view(&rec(Relation::Behind, None, Some(UpdateCode::GitDirty)), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert!(v.problem.is_none());
        // The check worked; the update is what acm refuses.
        assert!(v.refusal.unwrap().en().contains("uncommitted changes"));
        assert!(v.note.unwrap().en().contains("new commits"));
        let v = view(&rec(Relation::Ahead, None, None), &f).unwrap();
        assert_eq!(v.state, UpdateState::Latest);
        let v = view(&rec(Relation::Diverged, None, None), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert!(v.refusal.unwrap().en().contains("diverged"));
        assert_eq!(v.note, None);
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
        // The scan reads no HEAD from a reftable: the reftable is the reason.
        f.head = None;
        assert_eq!(unchecked_tree(&f, &[]), Some(Skip::Reftable));
        std::fs::remove_dir(top.join(".git/reftable")).unwrap();
        assert_eq!(unchecked_tree(&f, &[]), Some(Skip::NoHead));
        let mut file = f.clone();
        file.head = Some("1".repeat(40));
        file.git_dir = tmp.path().join("gitfile");
        std::fs::write(&file.git_dir, "gitdir: elsewhere").unwrap();
        assert_eq!(unchecked_tree(&file, &[]), Some(Skip::NotDir));
    }

    /// Only the expectations acm makes become commands.
    #[test]
    fn broken_expectations_are_refused() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let ok = |branch: &str, from: &str, to: &str| {
            checked(&Expect::GitFastForward {
                toplevel: PathBuf::from(r"C:\r"),
                branch: branch.into(),
                from: from.into(),
                to: to.into(),
            })
            .is_ok()
        };
        assert!(ok("main", &a, &b));
        assert!(!ok("main", &a, &a), "nowhere to move");
        assert!(!ok("-x", &a, &b));
        assert!(!ok("main", "HEAD", &b));
        assert!(!ok("main", &a, "--hard"));
        assert!(
            checked(&Expect::GitFastForward {
                toplevel: PathBuf::from("relative"),
                branch: "main".into(),
                from: a.clone(),
                to: b.clone(),
            })
            .is_err()
        );
        assert!(
            checked(&Expect::Switch {
                file: PathBuf::from(r"C:\x"),
                key: Vec::new(),
                enabled: true,
            })
            .is_err()
        );
    }
}
