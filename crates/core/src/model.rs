//! Asset model. Serialises exactly to `ui/src/lib/types.ts` (camelCase JSON).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::text::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Skill,
    Mcp,
    Agent,
    Command,
    Plugin,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Skill => "skill",
            Kind::Mcp => "mcp",
            Kind::Agent => "agent",
            Kind::Command => "command",
            Kind::Plugin => "plugin",
        }
    }
}

/// Harnesses in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessId {
    Claude,
    Copilot,
    Opencode,
    Codex,
    Strata,
}

impl HarnessId {
    pub const ALL: [HarnessId; 5] = [
        HarnessId::Claude,
        HarnessId::Copilot,
        HarnessId::Opencode,
        HarnessId::Codex,
        HarnessId::Strata,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HarnessId::Claude => "Claude Code",
            HarnessId::Copilot => "Copilot",
            HarnessId::Opencode => "OpenCode",
            HarnessId::Codex => "Codex",
            HarnessId::Strata => "Strata",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            HarnessId::Claude => "claude",
            HarnessId::Copilot => "copilot",
            HarnessId::Opencode => "opencode",
            HarnessId::Codex => "codex",
            HarnessId::Strata => "strata",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    User,
    Project,
    Local,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
            Scope::Local => "local",
        }
    }
}

/// Where a harness reads the asset from. Declaration order is the preference
/// when one harness reaches the same real path through several locations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Direct,
    Link,
    Plugin,
    Shared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateState {
    Available,
    Latest,
    Unchecked,
    Unknown,
}

/// How acm checks (and updates) an asset (P5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMethod {
    /// A shared skill installed by the skills tool (`.skill-lock.json`).
    SkillLock,
    /// A skill read through a link whose real folder is in a git working tree.
    Git,
    /// A Claude Code plugin (its official CLI).
    ClaudePlugin,
    /// A Copilot plugin (its official CLI).
    CopilotPlugin,
    /// A skill / agent / command inside a plugin: updated with the plugin.
    ViaPlugin,
}

/// What the screen shows about checking and updating an asset (P5). The
/// state itself is [`Asset::update`]; this says how, and why not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<UpdateMethod>,
    pub can_check: bool,
    pub can_apply: bool,
    /// Why acm cannot check or update it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Text>,
    /// The installed version (a 7-digit hash or a version string).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    /// Why the last check failed (made from the stored code each time).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Text>,
    /// What the last check found besides the state (made from the record
    /// each time): how many commits a working tree is behind, whether the
    /// local copy of a marketplace has another version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Text>,
    /// The record is older than 24 hours.
    #[serde(skip_serializing_if = "is_false")]
    pub stale: bool,
    /// What a check asks over the network (said before it runs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Text>,
    /// The command the person can run themselves (not translated).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    /// The asset id of the plugin it comes with ([`UpdateMethod::ViaPlugin`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Where it comes from: `owner/repo`, a git host, `name@marketplace`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_in_repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
}

/// Facts the scan found for checking updates (P5). Never serialised.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateFacts {
    pub lock: Option<LockFacts>,
    pub git: Option<GitFacts>,
    pub plugin: Option<PluginFacts>,
    /// The asset id of the plugin that ships this item.
    pub parent_plugin: Option<String>,
}

/// One entry of `.skill-lock.json`, as written (unknown keys left out).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockFacts {
    /// The lock file the entry is in.
    pub file: PathBuf,
    /// The key under `skills`, in its own case.
    pub key: String,
    /// The `version` of the whole file.
    pub version: Option<u64>,
    pub source: Option<String>,
    pub source_type: Option<String>,
    pub source_url: Option<String>,
    /// `ref`
    pub git_ref: Option<String>,
    pub commit: Option<String>,
    pub skill_path: Option<String>,
    pub skill_name: Option<String>,
    pub skill_folder_hash: Option<String>,
    pub install_mode: Option<String>,
    pub plugin_name: Option<String>,
    pub updated_at: Option<String>,
    /// The canonical skill folder (`~/.agents/skills/<name>`).
    pub folder: PathBuf,
}

/// The git working tree a linked skill's real folder is in, read from the
/// files of `.git` (git is not started by the scan).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitFacts {
    pub toplevel: PathBuf,
    pub git_dir: PathBuf,
    /// The commit `HEAD` points at (`None` when it cannot be read).
    pub head: Option<String>,
    /// The branch `HEAD` is on (`None` when detached).
    pub branch: Option<String>,
}

/// An installed plugin, as its harness records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFacts {
    pub harness: HarnessId,
    /// `name@marketplace`
    pub key: String,
    pub scope: Scope,
    pub version: Option<String>,
    pub git_commit_sha: Option<String>,
    pub install_path: Option<PathBuf>,
    pub marketplace: Option<String>,
    /// Installed from a folder marketplace of Copilot (`directory` in
    /// `~/.copilot/settings.json`): its CLI clears such copies on every
    /// command, so acm neither checks nor updates it.
    pub from_directory: bool,
}

/// Error codes of the updates (P5), on the wire as `error` (`ui/src/lib/
/// types.ts`, `WriteErrorCode`). The codes the writes already had
/// (`stale`, `not_found`, `link`, `cli_failed`, ...) are not repeated here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCode {
    /// acm does not update this asset (the reason says why).
    NotUpdatable,
    /// acm cannot restore this backup (an update by an official CLI).
    NotRestorable,
    /// GitHub's rate limit is used up.
    RateLimited,
    /// The network failed (also what the check records as `network`).
    FetchFailed,
    TooLarge,
    /// The skill's folder is not in the source's file list.
    FolderMissing,
    /// The source changed while acm was fetching it.
    UpstreamChanged,
    /// The remote moved after the check: a new plan gets through.
    RemoteMoved,
    GitDirty,
    GitDetached,
    GitNoUpstream,
    GitLocalUpstream,
    GitUpstreamGone,
    GitDiverged,
    GitAhead,
    GitAuth,
    GitTimeout,
    GitUnsafeDir,
    GitLocked,
    GitMissing,
    GitTooOld,
    GitFailed,
    GitLfs,
    GitGitlink,
    GitSymlink,
    GitFilter,
    GitShallow,
    /// The marketplace declares a command that needs the person's approval.
    CliRefusedCommand,
}

impl UpdateCode {
    pub const ALL: [UpdateCode; 28] = [
        UpdateCode::NotUpdatable,
        UpdateCode::NotRestorable,
        UpdateCode::RateLimited,
        UpdateCode::FetchFailed,
        UpdateCode::TooLarge,
        UpdateCode::FolderMissing,
        UpdateCode::UpstreamChanged,
        UpdateCode::RemoteMoved,
        UpdateCode::GitDirty,
        UpdateCode::GitDetached,
        UpdateCode::GitNoUpstream,
        UpdateCode::GitLocalUpstream,
        UpdateCode::GitUpstreamGone,
        UpdateCode::GitDiverged,
        UpdateCode::GitAhead,
        UpdateCode::GitAuth,
        UpdateCode::GitTimeout,
        UpdateCode::GitUnsafeDir,
        UpdateCode::GitLocked,
        UpdateCode::GitMissing,
        UpdateCode::GitTooOld,
        UpdateCode::GitFailed,
        UpdateCode::GitLfs,
        UpdateCode::GitGitlink,
        UpdateCode::GitSymlink,
        UpdateCode::GitFilter,
        UpdateCode::GitShallow,
        UpdateCode::CliRefusedCommand,
    ];

    /// The code as the wire and `updates.json` carry it.
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateCode::NotUpdatable => "not_updatable",
            UpdateCode::NotRestorable => "not_restorable",
            UpdateCode::RateLimited => "rate_limited",
            UpdateCode::FetchFailed => "fetch_failed",
            UpdateCode::TooLarge => "too_large",
            UpdateCode::FolderMissing => "folder_missing",
            UpdateCode::UpstreamChanged => "upstream_changed",
            UpdateCode::RemoteMoved => "remote_moved",
            UpdateCode::GitDirty => "git_dirty",
            UpdateCode::GitDetached => "git_detached",
            UpdateCode::GitNoUpstream => "git_no_upstream",
            UpdateCode::GitLocalUpstream => "git_local_upstream",
            UpdateCode::GitUpstreamGone => "git_upstream_gone",
            UpdateCode::GitDiverged => "git_diverged",
            UpdateCode::GitAhead => "git_ahead",
            UpdateCode::GitAuth => "git_auth",
            UpdateCode::GitTimeout => "git_timeout",
            UpdateCode::GitUnsafeDir => "git_unsafe_dir",
            UpdateCode::GitLocked => "git_locked",
            UpdateCode::GitMissing => "git_missing",
            UpdateCode::GitTooOld => "git_too_old",
            UpdateCode::GitFailed => "git_failed",
            UpdateCode::GitLfs => "git_lfs",
            UpdateCode::GitGitlink => "git_gitlink",
            UpdateCode::GitSymlink => "git_symlink",
            UpdateCode::GitFilter => "git_filter",
            UpdateCode::GitShallow => "git_shallow",
            UpdateCode::CliRefusedCommand => "cli_refused_command",
        }
    }

    /// The code of [`UpdateCode::as_str`], read back.
    pub fn parse(s: &str) -> Option<UpdateCode> {
        UpdateCode::ALL.into_iter().find(|c| c.as_str() == s)
    }

    /// A failure that a new plan (or check) gets through.
    pub fn retryable(self) -> bool {
        matches!(self, UpdateCode::RemoteMoved | UpdateCode::UpstreamChanged)
    }
}

/// Error codes of the marketplaces (stage M), on the wire as `error`
/// (`ui/src/lib/types.ts`, `WriteErrorCode`). The codes the writes and the
/// updates already have (`stale`, `not_restorable`, `cli_failed`, ...) are
/// not repeated here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MarketCode {
    /// The source is not one acm passes to the CLI (`file://`, ssh, a
    /// relative path, a URL with user information, ...).
    #[serde(rename = "market_source_invalid")]
    SourceInvalid,
    /// The branch or tag is not one acm passes along, or the source takes
    /// none (the error belongs to that field of the form).
    #[serde(rename = "market_ref_invalid")]
    RefInvalid,
    /// The marketplace's name is not one acm passes to the CLI.
    #[serde(rename = "market_name_invalid")]
    NameInvalid,
    /// The name is reserved by the harness.
    #[serde(rename = "market_reserved")]
    Reserved,
    /// A marketplace of that name is registered already.
    #[serde(rename = "market_exists")]
    Exists,
    /// The row is not in the list as it is now (a new plan gets through).
    #[serde(rename = "market_not_found")]
    NotFound,
    /// acm does not remove this one (the row's reason says why).
    #[serde(rename = "market_not_removable")]
    NotRemovable,
    /// Copilot did not remove it because plugins are installed from it.
    #[serde(rename = "market_has_plugins")]
    HasPlugins,
}

impl MarketCode {
    pub const ALL: [MarketCode; 8] = [
        MarketCode::SourceInvalid,
        MarketCode::RefInvalid,
        MarketCode::NameInvalid,
        MarketCode::Reserved,
        MarketCode::Exists,
        MarketCode::NotFound,
        MarketCode::NotRemovable,
        MarketCode::HasPlugins,
    ];

    /// The code as the wire carries it.
    pub fn as_str(self) -> &'static str {
        match self {
            MarketCode::SourceInvalid => "market_source_invalid",
            MarketCode::RefInvalid => "market_ref_invalid",
            MarketCode::NameInvalid => "market_name_invalid",
            MarketCode::Reserved => "market_reserved",
            MarketCode::Exists => "market_exists",
            MarketCode::NotFound => "market_not_found",
            MarketCode::NotRemovable => "market_not_removable",
            MarketCode::HasPlugins => "market_has_plugins",
        }
    }

    /// The code of [`MarketCode::as_str`], read back.
    pub fn parse(s: &str) -> Option<MarketCode> {
        MarketCode::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// One harness that reads an asset, with its own state and whether acm can
/// switch it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reader {
    pub harness: HarnessId,
    pub via: Via,
    /// State in this harness; `null` when it cannot be told.
    pub enabled: Option<bool>,
    /// acm can switch it in this harness (P4a).
    pub switchable: bool,
    /// Why it cannot be switched (when `switchable` is false).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Text>,
}

impl Reader {
    pub fn new(harness: HarnessId, via: Via, enabled: Option<bool>) -> Self {
        Self {
            harness,
            via,
            enabled,
            switchable: false,
            reason: None,
        }
    }
}

/// How an MCP server entry is written, for the switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpForm {
    /// `~/.claude.json#mcpServers` (user).
    ClaudeUser,
    /// `~/.claude.json#projects[<key>].mcpServers` (local).
    ClaudeLocal,
    /// `<project>/.mcp.json` (project).
    ClaudeMcpJson,
    /// `~/.copilot/mcp-config.json#mcpServers`.
    Copilot,
    /// VS Code's `mcp.json#servers`.
    VsCode,
    /// OpenCode `mcp.<name>`.
    OpencodeV1,
    /// OpenCode `mcp.servers.<name>`.
    OpencodeV2,
    /// Codex `[mcp_servers.<name>]`.
    Codex,
    /// Strata `state.json#agentTools.custom[]`.
    Strata,
}

/// Facts the switch needs about where an asset is written. Never serialised.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Origin {
    #[default]
    None,
    /// A skill / agent / command folder entry.
    Files {
        /// Folder and frontmatter names.
        names: Vec<String>,
        /// The path each harness reads it from (before links are resolved).
        seen: Vec<(HarnessId, PathBuf)>,
        /// `disable: true` in the frontmatter (OpenCode agents).
        fm_disabled: bool,
    },
    Mcp {
        form: McpForm,
        config: PathBuf,
        name: String,
        /// The raw key of `projects[...]` in `~/.claude.json`.
        project_key: Option<String>,
        /// `.mcp.json` server approved (re-enabling makes it connect).
        approved: bool,
        /// Off by a record acm does not write (a project's settings file):
        /// why it cannot be switched here.
        blocked: Option<Text>,
    },
    Plugin {
        key: String,
        config: PathBuf,
    },
    /// Moved aside by acm: an entry of `~/.acm/disabled/ledger.json`.
    Stashed {
        entry: String,
        /// The same item is back in its old place.
        clash: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Github,
    Plugin,
    Manual,
    Marketplace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub kind: SourceKind,
    pub label: String,
}

impl Source {
    pub fn manual() -> Self {
        Self {
            kind: SourceKind::Manual,
            label: String::new(),
        }
    }

    pub fn github(label: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Github,
            label: label.into(),
        }
    }

    pub fn plugin(label: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Plugin,
            label: label.into(),
        }
    }

    /// `unknown` without a source, `unchecked` otherwise. The scan's first
    /// state; `crate::update::annotate` puts the checks over it (P5).
    pub fn update_state(&self) -> UpdateState {
        if self.kind == SourceKind::Manual {
            UpdateState::Unknown
        } else {
            UpdateState::Unchecked
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Stdio,
    Http,
    Sse,
    Unknown,
}

/// Shape of an MCP server. Values (args, env, headers, URL query) never appear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSummary {
    pub transport: Transport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arg_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env_keys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_keys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub description: String,
    pub readers: Vec<Reader>,
    pub scope: Scope,
    pub source: Source,
    pub enabled: Option<bool>,
    pub update: UpdateState,
    pub updated_at: Option<String>,
    /// When the update state was last checked (ISO 8601).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    /// How acm checks and updates it (P5); none for an unknown source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_info: Option<UpdateInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub shared_real_path: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Text>,
    /// Switched off by acm moving it to `~/.acm/disabled/`.
    #[serde(skip_serializing_if = "is_false")]
    pub stashed: bool,
    /// Absolute file served by the content endpoint. Never serialised.
    #[serde(skip)]
    pub content_path: Option<PathBuf>,
    /// Where the switch writes. Never serialised.
    #[serde(skip)]
    pub origin: Origin,
    /// What the update checks need (P5). Never serialised.
    #[serde(skip)]
    pub upd: UpdateFacts,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Harness {
    pub id: HarnessId,
    pub name: String,
    pub detected: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssetsResponse {
    pub assets: Vec<Asset>,
    pub harnesses: Vec<Harness>,
    /// Problems that belong to no harness (acm's own ledger).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Text>,
    /// The last update checks, as stored (P5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates: Option<UpdatesSummary>,
    /// Which official CLIs were found (plugin switches). Never serialised.
    #[serde(skip)]
    pub cli: CliFound,
}

/// The update checks as a whole (P5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesSummary {
    /// When the last check of everything ran to its end (ISO 8601; a check
    /// of one asset or a stopped one leaves it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub stale: bool,
    /// How many requests a check of everything sends to GitHub.
    pub github_queries: u32,
    /// How many git repositories a check of everything asks.
    pub git_repos: u32,
    /// acm does not ask GitHub before this time (ISO 8601).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limited_until: Option<String>,
    pub failed: Vec<FailedCheck>,
}

/// An asset whose last check failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedCheck {
    pub asset_id: String,
    pub name: String,
    pub problem: Text,
}

/// The official CLIs (and git) as the scan found them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CliFound {
    pub claude: CliState,
    pub copilot: CliState,
    /// git, for the updates of git working trees (P5).
    pub git: CliState,
    /// Codex, for its marketplaces (stage M): found on `PATH` only, and
    /// never [`CliState::Moved`] (acm itself follows `CODEX_HOME`).
    pub codex: CliState,
}

/// Whether an official CLI can switch plugins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CliState {
    /// Not found on `PATH`.
    #[default]
    Missing,
    Ready,
    /// Found, but this environment variable sends it to another settings
    /// folder than the one acm reads.
    Moved(&'static str),
}

/// `GET /api/assets/{id}/content`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssetContent {
    pub file: String,
    pub path: String,
    pub text: String,
    pub truncated: bool,
}
