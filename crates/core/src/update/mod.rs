//! Updates (P5): finding out whether an asset has a newer version, and
//! updating it through a plan, like every other write.
//!
//! Three ways ([`UpdateMethod`]), decided by the scan without the network
//! ([`method`]):
//!
//! - a shared skill the skills tool installed (`.skill-lock.json`): checked
//!   against GitHub's file list of its source, updated by acm itself with
//!   the guarded writes ([`lock`]);
//! - a skill read through a link whose real folder is a git working tree:
//!   checked with `git ls-remote`, updated by a fast-forward merge ([`git`]);
//! - a plugin of Claude Code or Copilot: compared with the local copy of
//!   its marketplace, updated by the official CLI ([`plugins`]).
//!
//! Nothing is checked unless the person asks: the scan only lays the
//! stored results ([`state`]) over the list ([`annotate`]). A check
//! ([`check_all`]) and a plan ([`plan_update`]) are the only steps that use
//! the network or start git. The plan is applied by
//! [`crate::write::engine::apply`]: a plan of file changes as any other
//! (the lock-file skills), or one of commands, which the engine runs
//! between [`precheck`] and [`verify`].
//!
//! The pieces this module hands out to the per-method modules are fixed
//! here (the foundation, unit F). The lock-file skills (stage 1), the git
//! working trees (stage 2) and the plugins, by their official CLIs (stage
//! 3), are updated.

pub mod error;
pub mod git;
pub mod gitobj;
pub mod lock;
pub mod method;
pub mod names;
pub mod plugins;
pub mod restore;
pub mod state;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

pub use error::UpdateError;

use crate::cli::{ChildEnv, RunError, RunLimits, RunOutput};
use crate::market::net::Fetch;
use crate::model::{Asset, AssetsResponse, HarnessId, UpdateInfo, UpdateMethod, UpdateState};
use crate::paths::{GitPhase, Paths};
use crate::scan::util::iso8601;
use crate::text::Text;
use crate::write::engine::{CliCommand, Expect, Plan, WriteError};

/// GitHub's endpoints for the lock-file skills (the API and the raw
/// files). Fixed in production; tests point both at a local server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubBase {
    /// `https://api.github.com`
    pub api: String,
    /// `https://raw.githubusercontent.com`
    pub raw: String,
}

impl GithubBase {
    pub fn production() -> Self {
        GithubBase {
            api: "https://api.github.com".into(),
            raw: "https://raw.githubusercontent.com".into(),
        }
    }

    /// Both endpoints at one base URL (a test server), without its
    /// trailing `/`.
    pub fn at(base: &str) -> Self {
        let base = base.trim_end_matches('/').to_string();
        GithubBase {
            api: base.clone(),
            raw: base,
        }
    }
}

/// What a check or a plan needs besides the network.
#[derive(Debug, Clone, Copy)]
pub struct CheckCtx<'a> {
    pub paths: &'a Paths,
    pub github: &'a GithubBase,
    pub now: SystemTime,
    /// Set to stop a check while it is still reading: what is left is not
    /// asked, and what was found so far is kept.
    pub cancel: &'a AtomicBool,
}

impl CheckCtx<'_> {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// `POST /api/updates/check`: every asset acm can check, or these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRequest {
    #[serde(default)]
    pub asset_ids: Option<Vec<String>>,
}

/// What GitHub said about its rate limit during a check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining: Option<u32>,
    /// When the limit is reset (ISO 8601).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<String>,
}

/// The answer to a check (`UpdateCheckResponse`). The screen reads the
/// list again for the states themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    pub checked_at: String,
    /// Assets checked that have a newer version, switched-off ones left out
    /// (as the list counts them).
    pub available: u32,
    pub latest: u32,
    /// Assets whose check failed.
    pub failed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github: Option<GithubRate>,
    /// The check was stopped before its end ([`CheckCtx::cancel`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
}

/// What the checks of one method add to the report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckPart {
    pub github: Option<GithubRate>,
}

/// `POST /api/update-plans`
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    pub asset_id: String,
}

/// What can be undone after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UndoScope {
    /// Byte for byte, from the backup (the lock-file skills).
    Full,
    /// `git reset --keep` to the commit before (as long as nothing was
    /// committed or changed after it).
    Git,
    /// Not by acm (the official CLIs).
    None,
}

/// One use of the network a plan makes or made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkUse {
    pub host: String,
    pub what: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

/// A commit an update brings (git).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    /// Short sha.
    pub sha: String,
    /// Its subject, on one line, not translated.
    pub subject: String,
}

/// The commits of an update: how many, and the first ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commits {
    pub count: u32,
    pub list: Vec<CommitInfo>,
}

/// The skill folder an update rewrites (the lock-file skills). The files
/// that change are the plan's `Role::File` changes under `root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// The canonical folder (`~/.agents/skills/<name>`).
    pub root: PathBuf,
    /// Files left as they are (added by the person, or changed by them and
    /// gone from the source), relative to `root` with `/`.
    pub kept: Vec<String>,
    /// Files changed by the person that the update overwrites.
    pub overwritten_local: Vec<String>,
    /// Files that can run (by extension or mode) that the update adds or
    /// changes.
    pub executables: Vec<String>,
}

/// What a fast-forward of a git working tree changes (P5c), for the
/// confirmation screen. Its files are not changes of the plan (git writes
/// them): they are listed here, relative to the toplevel with `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitPlanInfo {
    pub toplevel: PathBuf,
    pub branch: String,
    pub remote: String,
    /// The remote's host only (`None` for a remote on this PC).
    pub host: Option<String>,
    pub added: u32,
    pub modified: u32,
    pub removed: u32,
    /// The first files that change (at most
    /// [`crate::write::display::MAX_FOLDER_PATHS`]), in git's order, with
    /// `create`, `edit` or `delete`.
    pub files: Vec<(String, &'static str)>,
    /// Files that can run (by extension or mode) that the update adds or
    /// changes (at most [`crate::write::display::MAX_FOLDER_PATHS`]; a
    /// caution counts the rest).
    pub executables: Vec<String>,
    /// The settings of the working tree that start programs or send git
    /// elsewhere: names and scopes, never values.
    pub config: Vec<git::ConfigName>,
    /// The hooks the repository has, by name (acm does not run them).
    pub hooks: Vec<String>,
}

/// What an update plan is about, for the confirmation screen
/// (`crate::write::display` makes `UpdatePlanView` from it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePlanInfo {
    pub method: UpdateMethod,
    pub asset_id: String,
    pub asset_name: String,
    /// The installed version and the new one (7-digit hashes or versions).
    pub from: String,
    pub to: String,
    /// Where it comes from (`owner/repo`, a host, `name@marketplace`).
    pub origin: String,
    /// The harnesses that read it.
    pub readers: Vec<HarnessId>,
    /// The new version is used after the harness starts again.
    pub restart: bool,
    pub undo: UndoScope,
    pub folder: Option<FolderInfo>,
    pub commits: Option<Commits>,
    pub network: Vec<NetworkUse>,
    pub cautions: Vec<Text>,
    /// Other assets the same update changes (a git working tree), by id;
    /// the asset updated is not among them.
    pub affected_assets: Vec<String>,
    /// Files that change besides those of the assets acm lists (git).
    pub other_files: Option<u32>,
    /// What a git fast-forward changes (P5c).
    pub git: Option<GitPlanInfo>,
    /// What an official CLI's update may change and bring (P5d).
    pub plugin: Option<plugins::PluginPlanInfo>,
}

/// How an applied update (or, stage M, a marketplace's command) ended
/// ([`crate::write::engine::Outcome`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutcomeKind {
    Updated,
    /// It was already up to date (an official CLI said so).
    UpToDate,
    /// The CLI skipped it (its reason is in the notes).
    Skipped,
    /// A marketplace was added (stage M).
    Added,
    /// The marketplace was registered already: nothing changed.
    AlreadyAdded,
    /// A marketplace was removed.
    Removed,
    /// Copilot answered with its list of marketplaces.
    Listed,
}

/// `ApplyResult.outcome`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    pub kind: OutcomeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl UpdatePlanInfo {
    /// The outcome of this plan once its files are written.
    pub fn updated(&self) -> UpdateOutcome {
        UpdateOutcome {
            kind: OutcomeKind::Updated,
            from: Some(self.from.clone()),
            to: Some(self.to.clone()),
        }
    }
}

/// What a command of an update left, as [`verify`] found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verified {
    /// Cautions for the result (shown, not failures).
    pub notes: Vec<Text>,
    pub outcome: Option<UpdateOutcome>,
}

/// The state [`precheck`] found right before a command ran, for
/// [`verify`] to compare with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Before {
    Git(git::GitBefore),
    Plugin(plugins::PluginBefore),
}

/// Laid over every scan: the method and update info of each asset
/// ([`method::annotate`]), then the stored checks ([`state::overlay`]).
/// Neither uses the network or starts a program, and both can run again
/// on a list they already annotated.
pub fn annotate(resp: &mut AssetsResponse, paths: &Paths, store: &state::Store) {
    method::annotate(resp, paths);
    state::overlay(resp, store, SystemTime::now());
}

/// The method of an asset, when acm can check it.
fn checkable(a: &Asset) -> Option<UpdateMethod> {
    let info = a.update_info.as_ref()?;
    if !info.can_check {
        return None;
    }
    info.method
}

/// The assets a check covers: every one acm can check, or those asked for
/// (an item inside a plugin stands for its plugin).
fn targets<'a>(scan: &'a AssetsResponse, req: &CheckRequest) -> Vec<&'a Asset> {
    let wanted: Option<Vec<&str>> = req.asset_ids.as_ref().map(|ids| {
        let mut v: Vec<&str> = Vec::new();
        for id in ids {
            v.push(id.as_str());
            let parent = scan
                .assets
                .iter()
                .find(|a| a.id == *id)
                .and_then(|a| a.update_info.as_ref())
                .and_then(|i| i.parent.as_deref());
            if let Some(p) = parent {
                v.push(p);
            }
        }
        v
    });
    scan.assets
        .iter()
        .filter(|a| wanted.as_ref().is_none_or(|w| w.contains(&a.id.as_str())))
        .filter(|a| checkable(a).is_some_and(|m| m != UpdateMethod::ViaPlugin))
        .collect()
}

/// Checks the assets of `scan` (all, or those of `req`) and stores what it
/// found in `updates.json`. Lock-file skills ask GitHub through `fetcher`
/// (none: they fail as `fetch_failed`, the rest still runs), git working
/// trees ask their remotes, plugins are compared with local copies.
///
/// git runs on the calling thread: call this off the async threads
/// (`spawn_blocking` and the runtime's `block_on`). The caller holds the
/// lock of the updates (one check or plan at a time).
pub async fn check_all<F: Fetch>(
    ctx: &CheckCtx<'_>,
    fetcher: Option<&F>,
    scan: &AssetsResponse,
    req: &CheckRequest,
) -> CheckReport {
    let mut store = state::Store::load(ctx.paths);
    let chosen = targets(scan, req);
    let of = |m: &[UpdateMethod]| -> Vec<&Asset> {
        chosen
            .iter()
            .copied()
            .filter(|a| checkable(a).is_some_and(|x| m.contains(&x)))
            .collect()
    };
    let mut part = CheckPart::default();
    lock::check(
        ctx,
        fetcher,
        &of(&[UpdateMethod::SkillLock]),
        &mut store,
        &mut part,
    )
    .await;
    if !ctx.cancelled() {
        git::check(ctx, &of(&[UpdateMethod::Git]), &mut store, &mut part);
    }
    if !ctx.cancelled() {
        plugins::check(
            ctx,
            &of(&[UpdateMethod::ClaudePlugin, UpdateMethod::CopilotPlugin]),
            &mut store,
            &mut part,
        );
    }
    // The time the list shows for the checks as a whole: a check of
    // everything that ran to its end.
    if req.asset_ids.is_none() && !ctx.cancelled() {
        store.last_full_check = iso8601(ctx.now);
    }
    if let Err(e) = store.save(ctx.paths) {
        log::warn!("更新の確認の結果を保存できませんでした: {e}");
    }
    // The states as the list will show them.
    let mut after = scan.clone();
    annotate(&mut after, ctx.paths, &store);
    let ids: Vec<&str> = chosen.iter().map(|a| a.id.as_str()).collect();
    let mut report = CheckReport {
        checked_at: iso8601(ctx.now).unwrap_or_default(),
        available: 0,
        latest: 0,
        failed: 0,
        github: part.github,
        cancelled: ctx.cancelled(),
    };
    for a in after.assets.iter().filter(|a| ids.contains(&a.id.as_str())) {
        match a.update {
            // Counted as the list counts them: a switched-off asset's newer
            // version is not (its detail still says so).
            UpdateState::Available if a.enabled == Some(false) => {}
            UpdateState::Available => report.available += 1,
            UpdateState::Latest => report.latest += 1,
            _ => {}
        }
        if a.update_info.as_ref().is_some_and(|i| i.problem.is_some()) {
            report.failed += 1;
        }
    }
    log::info!(
        "更新を確認しました(対象 {} 件、更新あり {}、最新 {}、失敗 {})",
        ids.len(),
        report.available,
        report.latest,
        report.failed
    );
    report
}

/// "acm does not support this method yet": what the skeletons answer.
pub(crate) fn not_yet() -> Text {
    crate::text!(
        "この方法の更新には、acm はまだ対応していません",
        "acm does not support updates of this kind yet"
    )
}

/// A plan that updates one asset, made from a fresh scan. The methods that
/// need the network (lock-file skills) or git (working trees) use them
/// here, before the person approves anything; nothing else is written
/// (git: objects only, see [`git`]). Same threads and lock as
/// [`check_all`]. `before_holding` is called once, right before the plan
/// starts to hold files ([`lock::plan_holding`]; the plans of commands
/// hold none), and not at all when it is refused or fails before.
pub async fn plan_update<F: Fetch>(
    ctx: &CheckCtx<'_>,
    fetcher: Option<&F>,
    scan: &AssetsResponse,
    req: &PlanRequest,
    before_holding: &(dyn Fn() + Sync),
) -> Result<Plan, UpdateError> {
    let asset = scan
        .assets
        .iter()
        .find(|a| a.id == req.asset_id)
        .ok_or(UpdateError::NotFound)?;
    if asset.stashed {
        return Err(UpdateError::not_updatable(
            crate::text::update::reason::stashed(),
        ));
    }
    // Whether acm updates it is the method's answer from the scan's facts,
    // without the stored checks laid over it: a refusal a check stored
    // (git: uncommitted changes, another git running, histories that
    // diverged; `state::overlay`) may be out of date, and the plan reads
    // the working tree again and refuses with its own code (and the files).
    let bare = method_only(scan, asset, ctx.paths);
    let info = bare.as_ref();
    let Some(method) = info.and_then(|i| i.method) else {
        return Err(UpdateError::not_updatable(crate::text!(
            "更新元が分からないため、acm では更新できません",
            "acm cannot update it because its update source is unknown"
        )));
    };
    if method == UpdateMethod::ViaPlugin {
        return Err(UpdateError::not_updatable(
            crate::text::update::reason::via_plugin(),
        ));
    }
    if let Some(i) = info.filter(|i| !i.can_apply) {
        return Err(UpdateError::not_updatable(i.reason.clone().unwrap_or_else(
            || crate::text!("acm では更新できません", "acm cannot update it"),
        )));
    }
    match method {
        UpdateMethod::SkillLock => {
            lock::plan_holding(ctx, fetcher, scan, asset, before_holding).await
        }
        UpdateMethod::Git => git::plan(ctx, scan, asset),
        UpdateMethod::ClaudePlugin | UpdateMethod::CopilotPlugin => plugins::plan(ctx, scan, asset),
        UpdateMethod::ViaPlugin => unreachable!("refused above"),
    }
}

/// The update info of `asset` as its method decides it ([`method::annotate`]
/// on that asset alone), without the stored checks ([`state::overlay`]).
fn method_only(scan: &AssetsResponse, asset: &Asset, paths: &Paths) -> Option<UpdateInfo> {
    let mut one = AssetsResponse {
        assets: vec![asset.clone()],
        harnesses: Vec::new(),
        errors: Vec::new(),
        updates: None,
        cli: scan.cli,
    };
    method::annotate(&mut one, paths);
    one.assets.pop().and_then(|a| a.update_info)
}

/// The plan's command is not one of an update (a switch).
fn not_an_update() -> WriteError {
    WriteError::Unsupported(crate::text!(
        "更新のコマンドではありません",
        "It is not a command of an update"
    ))
}

/// Right before a command of an update runs: the state it was planned
/// from must still hold (else `stale`, and nothing is started). What it
/// returns is handed to [`verify`].
pub fn precheck(paths: &Paths, cmd: &CliCommand) -> Result<Before, WriteError> {
    match &cmd.expect {
        // A marketplace's command has its own (`crate::market::manage`).
        Expect::Switch { .. } | Expect::Market(_) => Err(not_an_update()),
        Expect::GitFastForward { .. } | Expect::GitResetKeep { .. } => {
            git::precheck(paths, cmd).map(Before::Git)
        }
        Expect::PluginUpdate { .. } => plugins::precheck(paths, cmd).map(Before::Plugin),
    }
}

/// After a command of an update ran: whether it left what was expected.
/// A failure is not undone (the command may have changed more than acm
/// reads); its error says what acm found.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    out: &RunOutput,
    before: &Before,
) -> Result<Verified, WriteError> {
    match (&cmd.expect, before) {
        (Expect::GitFastForward { .. } | Expect::GitResetKeep { .. }, Before::Git(b)) => {
            git::verify(paths, cmd, out, b)
        }
        (Expect::PluginUpdate { .. }, Before::Plugin(b)) => plugins::verify(paths, cmd, out, b),
        _ => Err(not_an_update()),
    }
}

/// The environment a command of an update (or a switch, P4b, or a
/// marketplace's command, stage M) runs with: git's own
/// ([`Paths::git_env`], writing; git looks for the repository in its
/// working tree only, [`git::tree_env`]), the CLIs' ([`Paths::cli_env`])
/// or, for a marketplace, theirs with git kept quiet
/// ([`Paths::market_cli_env`]), in the command's folder. Claude Code also
/// gets [`CLAUDE_ENV`] ([`add_claude_env`]).
pub fn env_for(paths: &Paths, cmd: &CliCommand) -> ChildEnv {
    let mut env = match &cmd.expect {
        Expect::GitFastForward { toplevel, .. } | Expect::GitResetKeep { toplevel, .. } => {
            git::tree_env(&paths.git_env(GitPhase::Write), toplevel)
        }
        // `claude` gets `CLAUDE_ENV` there already.
        Expect::Market(_) => paths.market_cli_env(&cmd.program),
        Expect::Switch { .. } | Expect::PluginUpdate { .. } => {
            let mut env = paths.cli_env();
            add_claude_env(&mut env, &cmd.program);
            env
        }
    };
    env.cwd = cmd.cwd.clone();
    env
}

/// Adds [`CLAUDE_ENV`] to `env` when `program` is `claude`: the one place
/// every `claude` acm starts gets it from (switches, updates, marketplaces).
pub fn add_claude_env(env: &mut ChildEnv, program: &str) {
    if program == "claude" {
        env.vars.extend(
            CLAUDE_ENV
                .iter()
                .map(|(k, v)| (k.to_string(), std::ffi::OsString::from(v))),
        );
    }
}

/// What every `claude` acm starts gets on top of [`Paths::cli_env`] (the
/// switches of P4b, the updates of P5, and stage M through the same
/// function): no telemetry, and no traffic Claude Code does not need
/// (Claude Code's own variables). Measured in a fake home
/// (`tests/cli_real.rs`, Claude Code 2.1.310): the update, `enable` and
/// `disable` passed with each; with `DISABLE_TELEMETRY=1` alone the CLI
/// still connected to Anthropic on 49 of 50 runs, with
/// `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` on none of 9. The parent
/// decided to set both (docs/PLAN.md); one entry here takes either back.
pub const CLAUDE_ENV: [(&str, &str); 2] = [
    ("DISABLE_TELEMETRY", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
];

/// Why a command of an update did not run to its end, for the screen: the
/// runner's reason, and for git that the working tree may be left partway
/// when acm had to stop it (acm repairs nothing).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, e: &RunError) -> Text {
    match (&cmd.expect, e) {
        (
            Expect::GitFastForward { toplevel, .. } | Expect::GitResetKeep { toplevel, .. },
            RunError::Timeout(..),
        ) => Text::sentences([&e.text(paths), &git::left_partway(paths, toplevel)]),
        _ => e.text(paths),
    }
}

/// The limits of a command's run. Its own time limit comes first; a test's
/// (`Hooks::cli_timeout`) applies to commands without one. The official
/// CLIs print their result last (an update's, a marketplace's), so the end
/// of their output is kept.
pub fn limits_for(cmd: &CliCommand, test_timeout: Option<Duration>) -> RunLimits {
    let d = RunLimits::default();
    RunLimits {
        timeout: cmd.timeout.or(test_timeout).unwrap_or(d.timeout),
        keep_tail: matches!(cmd.expect, Expect::PluginUpdate { .. } | Expect::Market(_)),
        ..d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_bases() {
        let p = GithubBase::production();
        assert_eq!(p.api, "https://api.github.com");
        assert_eq!(p.raw, "https://raw.githubusercontent.com");
        let t = GithubBase::at("http://127.0.0.1:5123/");
        assert_eq!(t.api, "http://127.0.0.1:5123");
        assert_eq!(t.raw, t.api);
    }

    #[test]
    fn wire_shapes() {
        let r: CheckRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(r.asset_ids, None);
        let r: CheckRequest = serde_json::from_str(r#"{"assetIds":["a"]}"#).unwrap();
        assert_eq!(r.asset_ids, Some(vec!["a".to_string()]));
        let o = UpdateOutcome {
            kind: OutcomeKind::UpToDate,
            from: None,
            to: Some("1.1.0".into()),
        };
        assert_eq!(
            serde_json::to_value(&o).unwrap(),
            serde_json::json!({"kind": "upToDate", "to": "1.1.0"})
        );
        assert_eq!(
            serde_json::to_value(UndoScope::Git).unwrap(),
            serde_json::json!("git")
        );
    }
}
