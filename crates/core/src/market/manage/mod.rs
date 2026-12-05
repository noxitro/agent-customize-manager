//! Adding and removing marketplaces, and asking Copilot for its own list,
//! by the official CLIs (stage M), through plans like every other write.
//!
//! A plan of a marketplace runs commands only (`plugin marketplace
//! add|remove|list`, and for Copilot a check with `list --json`): it never
//! changes a file itself ([`crate::write::engine::check_mixed`]: its
//! changes are empty, and it does not mix with switches or updates). What
//! the CLI is expected to change is said on the confirmation
//! ([`MarketPlanInfo`]) and the files it rewrites are copied for the record
//! only ([`crate::write::engine::Plan::kept`]). Making a plan reads files
//! only: no network, no program started.
//!
//! The engine runs each command between [`precheck`] and [`verify`]:
//!
//! 1. [`precheck`]: the command is one acm makes (its harness's CLI, in
//!    `~/.acm/run`, an empty folder of acm's own), the CLI still writes
//!    where acm reads, the files it watches can be read as they are now,
//!    then the harness's own checks (the row is still as planned);
//!    anything else is `stale` or a refusal, and nothing is started;
//! 2. the kept files are copied to the backup (`manifest.json`: kind
//!    `toggle`, subject `market`, no entries, so older versions of acm
//!    find nothing to restore);
//! 3. the command runs with [`crate::paths::Paths::market_cli_env`];
//! 4. [`verify`] compares the files by value with what was expected.
//!
//! A failure is not undone (the CLI also changes state acm does not read),
//! and acm does not restore such a backup (`not_restorable`): the result
//! offers the opposite operation instead.
//!
//! The foundation (unit MF) fixes the shapes and the common checks here.
//! The input check ([`source`]) and the sentences ([`words`]) are in; the
//! plans and checks of each harness ([`claude`], [`copilot`], [`codex`])
//! are skeletons that refuse until units MC, MP and MX.

pub mod claude;
pub mod codex;
pub mod copilot;
pub mod source;
pub mod words;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cli::{RunError, RunOutput};
use crate::model::{AssetsResponse, HarnessId, Scope};
use crate::paths::Paths;
use crate::safefs::{SafeFs, normalize};
use crate::text::Text;
use crate::write::engine::{self, CliCommand, Expect, Outcome, Plan, Snap, WriteError};

use super::catalogs::CopilotListed;
use super::model::MarketplaceSource;
use source::SourceSpec;

/// What a plan does to a harness's marketplaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarketAction {
    Add,
    Remove,
    /// Copilot's own list (`plugin marketplace list --json`): a plan too,
    /// since its CLI may clear copies on any command (stage M's decision P0-1).
    List,
}

impl MarketAction {
    pub fn as_str(self) -> &'static str {
        match self {
            MarketAction::Add => "add",
            MarketAction::Remove => "remove",
            MarketAction::List => "list",
        }
    }
}

/// What a command of a marketplace's plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketRole {
    /// The operation itself.
    Run,
    /// A check before or after it (Copilot: `plugin list --json` before a
    /// removal with `--force`, `plugin marketplace list --json` after an
    /// addition that wrote nothing acm reads or after removing a row only
    /// its list had).
    Check,
}

impl MarketRole {
    fn as_str(self) -> &'static str {
        match self {
            MarketRole::Run => "run",
            MarketRole::Check => "check",
        }
    }
}

/// A plugin a removal takes along, or leaves (Codex), as the files say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependent {
    /// `name@marketplace` (never translated).
    pub key: String,
    pub scope: Option<Scope>,
    /// The project of a `project` or `local` record.
    pub project: Option<PathBuf>,
    /// Its switch in the settings (`None`: none there).
    pub enabled: Option<bool>,
    /// A record of its installation exists (not only a switch).
    pub installed: bool,
}

/// What a marketplace's command must leave, checked after it ran
/// ([`crate::write::engine::Expect::Market`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketExpect {
    pub harness: HarnessId,
    pub action: MarketAction,
    pub role: MarketRole,
    /// Known for a removal and for an addition from this PC; `None` for a
    /// remote source (the CLI names it).
    pub name: Option<String>,
    /// An addition: the checked input. A removal: the recorded source,
    /// when it passes the same check (to add it again).
    pub source: Option<SourceSpec>,
    /// Copilot's `--force`: only with the dependents the confirmation
    /// listed.
    pub force: bool,
    /// A removal: SHA-256 of the row's records and its dependents, as the
    /// plan read them (the command is not started once they changed).
    pub fingerprint: String,
    /// The plugins the removal takes along or leaves.
    pub dependents: Vec<Dependent>,
    /// The copies the CLI is expected to delete.
    pub gone: Vec<PathBuf>,
    /// The files read before and after the run (the plan's `kept`).
    pub watched: Vec<PathBuf>,
    /// Copilot: what the confirmation named as things its CLI may clear
    /// (only these may go, as a caution; stage M's decision P0-1): the
    /// `enabledPlugins` keys of plugins from directory marketplaces
    /// (`name@marketplace`) and their copies
    /// (`installed-plugins/<marketplace>/<plugin>`; a key never has a `/`).
    pub cleanup: Vec<String>,
    /// Copilot's removal: the names of its own list as the plan copied them
    /// (a row only that list has is checked against these, not against what
    /// is kept in memory; stage M's decision P1-2). An addition of any
    /// harness: the names there were, as far as the plan could know (the
    /// result offers undoing only for another one; P1-5).
    pub listed: Vec<String>,
}

impl MarketExpect {
    /// What the approval is bound to (see
    /// [`crate::write::engine::Expect::digest_material`]): everything here,
    /// in order, each list behind a tag of its own.
    pub fn digest_parts(&self) -> Vec<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = Vec::new();
        let mut put = |s: &[u8]| out.push(s.to_vec());
        put(self.harness.as_str().as_bytes());
        put(self.action.as_str().as_bytes());
        put(self.role.as_str().as_bytes());
        match &self.name {
            Some(n) => {
                put(b"name");
                put(n.as_bytes());
            }
            None => put(b"no-name"),
        }
        match &self.source {
            Some(s) => {
                put(b"source");
                put(s.canonical().as_bytes());
            }
            None => put(b"no-source"),
        }
        put(if self.force { b"force" } else { b"no-force" });
        put(self.fingerprint.as_bytes());
        for d in &self.dependents {
            put(b"dependent");
            put(d.key.as_bytes());
            put(match d.scope {
                Some(Scope::User) => b"user",
                Some(Scope::Project) => b"project",
                Some(Scope::Local) => b"local",
                None => b"-",
            });
            put(d
                .project
                .as_deref()
                .map(normalize)
                .unwrap_or_default()
                .as_bytes());
            put(match d.enabled {
                Some(true) => b"on",
                Some(false) => b"off",
                None => b"-",
            });
            put(if d.installed { b"installed" } else { b"switch" });
        }
        for p in &self.gone {
            put(b"gone");
            put(normalize(p).as_bytes());
        }
        for p in &self.watched {
            put(b"watched");
            put(normalize(p).as_bytes());
        }
        for e in &self.cleanup {
            put(b"cleanup");
            put(e.as_bytes());
        }
        for n in &self.listed {
            put(b"listed");
            put(n.as_bytes());
        }
        out
    }
}

/// How to add a removed marketplace again (`MarketSubject.readd`,
/// `ApplyResult.outcome.readd`). Made only from a source that passed the
/// input check ([`source::parse`]): a recorded URL with a user or a query
/// never gets here. One read back from a backup is checked again before it
/// is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Readd {
    harness: HarnessId,
    /// What the CLI is given (`owner/repo`, the URL, the path).
    source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git_ref: Option<String>,
}

impl Readd {
    pub fn of(harness: HarnessId, spec: &SourceSpec) -> Readd {
        Readd {
            harness,
            source: spec.arg().to_string(),
            git_ref: spec.git_ref().map(str::to_string),
        }
    }

    pub fn harness(&self) -> HarnessId {
        self.harness
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn git_ref(&self) -> Option<&str> {
        self.git_ref.as_deref()
    }
}

/// `POST /api/market/plans` (`MarketPlanRequest` in `ui/src/lib/types.ts`).
/// The row to remove is named by its id: no name the screen sends is
/// passed to a CLI.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum MarketPlanRequest {
    #[serde(rename_all = "camelCase")]
    Add {
        harness: HarnessId,
        source: String,
        #[serde(default)]
        git_ref: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Remove {
        harness: HarnessId,
        marketplace_id: String,
    },
    /// Copilot only.
    #[serde(rename_all = "camelCase")]
    List { harness: HarnessId },
}

impl MarketPlanRequest {
    pub fn harness(&self) -> HarnessId {
        match self {
            MarketPlanRequest::Add { harness, .. }
            | MarketPlanRequest::Remove { harness, .. }
            | MarketPlanRequest::List { harness } => *harness,
        }
    }

    pub fn action(&self) -> MarketAction {
        match self {
            MarketPlanRequest::Add { .. } => MarketAction::Add,
            MarketPlanRequest::Remove { .. } => MarketAction::Remove,
            MarketPlanRequest::List { .. } => MarketAction::List,
        }
    }
}

/// The harnesses whose marketplaces acm manages.
pub const HARNESSES: [HarnessId; 3] = [HarnessId::Claude, HarnessId::Copilot, HarnessId::Codex];

/// The command of `harness`'s CLI (`None` for a harness acm does not
/// manage marketplaces of).
pub fn program_of(harness: HarnessId) -> Option<&'static str> {
    match harness {
        HarnessId::Claude => Some("claude"),
        HarnessId::Copilot => Some("copilot"),
        HarnessId::Codex => Some("codex"),
        _ => None,
    }
}

/// A change the CLI is expected to make to a file or folder (all of them
/// predicted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WriteChange {
    Create,
    Edit,
    Delete,
}

/// One predicted write of the CLI, for the confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictedWrite {
    pub path: PathBuf,
    pub what: Text,
    pub change: WriteChange,
}

/// What becomes of the plugins of a removed marketplace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginsFate {
    /// The CLI uninstalls them (Claude Code, Copilot with `--force`).
    Uninstalled,
    /// They stay installed (Codex).
    Kept,
}

/// Other projects whose settings still name the marketplace (Claude Code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherProjects {
    pub count: u32,
    /// The first few.
    pub shown: Vec<PathBuf>,
}

/// One connection a CLI may make, for the confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketNetwork {
    pub host: String,
    pub what: Text,
    /// The program that connects (`git`, `gh`, `claude`, ...).
    pub by: String,
}

/// What a marketplace's plan is about, for the confirmation
/// (`crate::write::display` makes `MarketPlanView` from it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketPlanInfo {
    pub harness: HarnessId,
    pub action: MarketAction,
    pub name: Option<String>,
    pub force: bool,
    pub source: Option<MarketplaceSource>,
    /// How acm reads the source (which form it took it for).
    pub source_read: Option<Text>,
    pub writes: Vec<PredictedWrite>,
    pub plugins: Vec<Dependent>,
    pub plugins_fate: Option<PluginsFate>,
    pub other_projects: Option<OtherProjects>,
    pub network: Vec<MarketNetwork>,
    pub cautions: Vec<Text>,
    /// Copilot: the copies of plugins from directory marketplaces its CLI
    /// may clear on any command (stage M's decision P0-1).
    pub cleanup: Vec<PathBuf>,
    /// Copilot: the `enabledPlugins` keys of those plugins its CLI may take
    /// out of `settings.json` (`name@marketplace`).
    pub cleanup_entries: Vec<String>,
    /// A removal acm cannot offer to reverse (the recorded source does not
    /// pass the input check): said on the confirmation and with the result.
    pub no_readd: Option<Text>,
    /// The settings files with comments that the CLI rewrites, so that the
    /// comments are lost (stage M's decision S4: the plan is made, and the
    /// confirmation warns).
    pub comments_lost: Vec<PathBuf>,
}

/// The state [`precheck`] found right before a command ran, for
/// [`verify`]: each watched file as it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarketBefore {
    pub files: Vec<(PathBuf, Snap)>,
}

impl MarketBefore {
    /// The watched file `p` as it was before the run.
    pub fn file(&self, p: &std::path::Path) -> Option<&Snap> {
        let key = normalize(p);
        self.files
            .iter()
            .find(|(q, _)| normalize(q) == key)
            .map(|(_, s)| s)
    }
}

/// What a marketplace's command left, as [`verify`] found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verified {
    /// Cautions for the result (shown, not failures).
    pub notes: Vec<Text>,
    pub outcome: Option<Outcome>,
    /// The command itself showed the operation done: the checks listed
    /// after it are not run (Copilot's list after an addition that
    /// `settings.json` already shows; stage M's decision P1-4).
    pub checks_not_needed: bool,
}

/// A plan for `req`, from a fresh scan (`scan.cli`) and the files as they
/// are; `held` is Copilot's own list when it was asked for in the last 10
/// minutes. Reads files only: no network, no program started.
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
    held: Option<&[CopilotListed]>,
) -> Result<Plan, WriteError> {
    let harness = req.harness();
    if req.action() == MarketAction::List && harness != HarnessId::Copilot {
        return Err(WriteError::Unsupported(words::list_copilot_only()));
    }
    match harness {
        HarnessId::Claude => claude::plan(paths, scan, req),
        HarnessId::Copilot => copilot::plan(paths, scan, req, held),
        HarnessId::Codex => codex::plan(paths, scan, req),
        h => Err(WriteError::Unsupported(words::not_a_market_harness(h))),
    }
}

/// Why a command is not one acm runs for a marketplace.
fn not_ours() -> WriteError {
    WriteError::Unsupported(words::not_a_market_command())
}

/// Right before a marketplace's command runs (see the module docs). What
/// it returns is handed to [`verify`].
pub fn precheck(paths: &Paths, cmd: &CliCommand) -> Result<MarketBefore, WriteError> {
    let Expect::Market(m) = &cmd.expect else {
        return Err(not_ours());
    };
    // Its harness's CLI, started in acm's empty folder.
    let in_run_dir = cmd
        .cwd
        .as_ref()
        .is_some_and(|c| crate::update::names::same(c, &paths.run_dir()));
    if cmd.harness != Some(m.harness)
        || program_of(m.harness) != Some(cmd.program.as_str())
        || !in_run_dir
    {
        return Err(not_ours());
    }
    if let Some(var) = paths.cli_moved(&cmd.program) {
        return Err(WriteError::CliStart {
            code: "cli_unsupported",
            reason: words::cli_moved(var, &cmd.program),
        });
    }
    crate::update::plugins::run_dir_ready(paths).map_err(WriteError::Unsupported)?;
    // The files it watches, as they are now (never a denied one, never
    // through a link).
    let fs = SafeFs::new(paths);
    let mut files = Vec::new();
    for p in &m.watched {
        engine::check_path(paths, &fs, p, false)?;
        files.push((p.clone(), engine::snap_of(paths, &fs, p)?));
    }
    let before = MarketBefore { files };
    match m.harness {
        HarnessId::Claude => claude::precheck(paths, cmd, m, &before)?,
        HarnessId::Copilot => copilot::precheck(paths, cmd, m, &before)?,
        HarnessId::Codex => codex::precheck(paths, cmd, m, &before)?,
        _ => return Err(not_ours()),
    }
    Ok(before)
}

/// After a marketplace's command ran: whether it left what was expected
/// (by value, see the module docs). A failure is not undone. What the CLI
/// left in `~/.acm/run` is a caution.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let mut v = match m.harness {
        HarnessId::Claude => claude::verify(paths, cmd, m, out, before),
        HarnessId::Copilot => copilot::verify(paths, cmd, m, out, before),
        HarnessId::Codex => codex::verify(paths, cmd, m, out, before),
        _ => Err(not_ours()),
    }?;
    if let Some(n) = crate::update::plugins::run_dir_left(paths)
        && !v.notes.contains(&n)
    {
        v.notes.push(n);
    }
    Ok(v)
}

/// Why a marketplace's command did not run to its end, for the screen:
/// the runner's reason, and what a stopped CLI may leave behind (its
/// harness says where).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, m: &MarketExpect, e: &RunError) -> Text {
    match m.harness {
        HarnessId::Copilot => copilot::run_failed(paths, cmd, m, e),
        HarnessId::Codex => codex::run_failed(paths, cmd, m, e),
        _ => e.text(paths),
    }
}
