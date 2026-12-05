//! Marketplace model. Serialises exactly to the `Market*` types of
//! `ui/src/lib/types.ts` (camelCase JSON).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::HarnessId;
use crate::text::Text;

/// What a listing offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MarketKind {
    Mcp,
    Plugin,
    Skill,
}

/// One adapter (a listing source). Display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceId {
    McpRegistry,
    ClaudePlugins,
    CopilotPlugins,
    CodexPlugins,
    SkillRepos,
}

impl SourceId {
    pub const ALL: [SourceId; 5] = [
        SourceId::McpRegistry,
        SourceId::ClaudePlugins,
        SourceId::CopilotPlugins,
        SourceId::CodexPlugins,
        SourceId::SkillRepos,
    ];

    /// Folder name under `~/.acm/cache` and the id in the API.
    pub fn slug(self) -> &'static str {
        match self {
            SourceId::McpRegistry => "mcp-registry",
            SourceId::ClaudePlugins => "claude-plugins",
            SourceId::CopilotPlugins => "copilot-plugins",
            SourceId::CodexPlugins => "codex-plugins",
            SourceId::SkillRepos => "skill-repos",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            SourceId::McpRegistry => "MCP Registry",
            SourceId::ClaudePlugins => "Claude Code plugins",
            SourceId::CopilotPlugins => "Copilot plugins",
            SourceId::CodexPlugins => "Codex plugins",
            SourceId::SkillRepos => "Skill repositories",
        }
    }

    pub fn kind(self) -> MarketKind {
        match self {
            SourceId::McpRegistry => MarketKind::Mcp,
            SourceId::SkillRepos => MarketKind::Skill,
            _ => MarketKind::Plugin,
        }
    }

    pub fn harness(self) -> Option<HarnessId> {
        match self {
            SourceId::ClaudePlugins => Some(HarnessId::Claude),
            SourceId::CopilotPlugins => Some(HarnessId::Copilot),
            SourceId::CodexPlugins => Some(HarnessId::Codex),
            _ => None,
        }
    }
}

/// Whether the listing matches something installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Installed {
    /// Matched exactly (e.g. `name@marketplace`, or the lock file's source).
    Yes,
    /// Only the name matches something installed: maybe the same, maybe not.
    SameName,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    Homepage,
    Repository,
    Source,
}

/// An `https` link (checked by [`super::text::https_url`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub kind: LinkKind,
    pub url: String,
}

/// A remote endpoint of a registry server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpRemote {
    pub transport: String,
    /// `https` URL; `None` when the registry gave something else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A package a registry server can be run from (npm, PyPI, OCI, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPackage {
    pub registry: String,
    pub identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
}

/// How a registry server is reached.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct McpOffer {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remotes: Vec<McpRemote>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<McpPackage>,
}

/// One listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketItem {
    pub id: String,
    pub source: SourceId,
    pub kind: MarketKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// One line; may be empty (skills get theirs when the detail is opened).
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Marketplace name, or `owner/repo` for skill repositories.
    pub catalog: String,
    /// The row of its marketplace ([`Marketplace::id`]), for the listings
    /// of the plugin sources.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    pub installed: Installed,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// ISO 8601, when the listing says it was last updated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpOffer>,
    #[serde(skip_serializing_if = "is_false")]
    pub deprecated: bool,
    /// `GET /api/market/items/{id}` has more to say (fetched on demand).
    #[serde(skip_serializing_if = "is_false")]
    pub has_detail: bool,
    /// Path of the item inside its catalog (skills: `skills/x/SKILL.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Where the detail is fetched from. Never serialised.
    #[serde(skip)]
    pub detail_url: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Outcome of one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceState {
    /// Read or fetched as intended.
    Ok,
    /// Some catalogs were read, others could not be (see `messages`).
    Partial,
    /// The network failed; an older copy is shown.
    Stale,
    /// Nothing could be read.
    Error,
    /// Nothing is registered (e.g. no marketplace in Codex's config).
    None,
}

/// Where the listings of a source came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Network,
    Cache,
    Disk,
    Mixed,
}

/// The registry listing was cut at the page limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Limited {
    pub pages: usize,
    pub shown: usize,
}

// ---- marketplaces (stage M) ----------------------------------------------------

/// The kind of a marketplace's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarketSourceKind {
    /// `owner/repo` on GitHub.
    Github,
    /// Another git URL.
    Git,
    /// A `marketplace.json` at an `https` URL (Claude Code).
    Url,
    /// A folder on this PC.
    Directory,
    /// A `.json` file on this PC (Claude Code).
    File,
    /// Claude Code's built-in Anthropic directory.
    BuiltIn,
    /// Synced from claude.ai.
    Claudeai,
    /// A kind acm does not read (`npm`, `settings`, ...).
    Unknown,
}

/// Where a marketplace comes from, for the person. Never translated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceSource {
    pub kind: MarketSourceKind,
    /// `owner/repo`, the URL with its user information and query hidden
    /// (`mask_url`), or the path in the `~` form with user folder names
    /// hidden.
    pub shown: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// More about it: a path inside the repository, the sparse paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

/// What acm could read of a marketplace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MarketplaceState {
    /// Its manifest was read.
    Ok,
    /// acm's fetch failed; the previous copy is shown.
    Stale,
    /// Registered or declared, but there is no copy nor a copy of acm's.
    NotFetched,
    /// acm's fetch (without sign-in) was answered 404 or 403.
    Inaccessible,
    /// The folder or the manifest is not there.
    Missing,
    /// The manifest does not parse, or `plugins` is not a list.
    Invalid,
    /// A kind acm does not read (`npm`, `settings`, ...).
    Unsupported,
    /// On the network: not opened.
    NetworkPath,
    /// Claude Code's built-in directory, switched off.
    Off,
}

/// Where a marketplace's row comes from (and so whether the CLI can
/// remove it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MarketplaceLayer {
    /// Registered for the person (Claude Code: known and declared;
    /// Copilot: `settings.json`; Codex: `config.toml`).
    User,
    /// Claude Code: in `known_marketplaces.json` only.
    KnownOnly,
    /// Claude Code: declared in `settings.json` only (not fetched yet).
    DeclaredOnly,
    /// Copilot: a copy in its cache, registration unknown.
    CopyOnly,
    /// Copilot: only in the list its CLI answered.
    CliOnly,
    /// The harness's default.
    Default,
    /// Built into the harness.
    BuiltIn,
    /// Codex: the personal marketplace (`~/.agents/plugins`).
    Personal,
}

/// What a row's "last fetched" time is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FetchedBasis {
    /// The harness's own record (Claude Code's `lastUpdated`, Copilot's
    /// `freshness.json`).
    Recorded,
    /// When the copy was last modified.
    CopyTime,
    /// acm fetched it now.
    Network,
    /// acm's fetched copy.
    Cache,
    /// A folder on this PC, read where it is (no time).
    InPlace,
}

/// Why a marketplace is updated on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoUpdate {
    /// Its record or declaration says so.
    Explicit,
    /// One of the harness's official names, which update unless told
    /// otherwise.
    OfficialDefault,
}

/// The plugins installed from a marketplace, as the records count them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledCount {
    /// Different plugins.
    pub plugins: u32,
    /// Records per scope.
    pub user: u32,
    pub project: u32,
    pub local: u32,
}

/// What a plan of a marketplace needs to know about its row, besides what
/// the screen shows. Never serialised.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarketFacts {
    /// The name as the harness records it (in its own case).
    pub key: String,
    /// The files that record it (`known_marketplaces.json`,
    /// `settings.json`, `config.toml`).
    pub records: Vec<PathBuf>,
    /// The copy or the folder its manifest is read from.
    pub root: Option<PathBuf>,
    /// The manifest read, when one was.
    pub manifest: Option<PathBuf>,
    /// The copies the CLI takes away with it (under the harness's folder).
    pub gone: Vec<PathBuf>,
    /// How to add it again: only a recorded source that passes the input
    /// check (`crate::market::manage::source::parse`).
    pub readd: Option<crate::market::manage::Readd>,
}

/// One marketplace of a harness (`Marketplace` in `ui/src/lib/types.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Marketplace {
    /// `asset_id("mkt", "<harness>|<name in lower case>")`
    /// ([`crate::market::catalogs::row_id`]).
    pub id: String,
    pub harness: HarnessId,
    /// Never translated.
    pub name: String,
    pub source: MarketplaceSource,
    /// `None` when it cannot be counted (the reason is in a title).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugins: Option<u32>,
    pub installed: InstalledCount,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub state: MarketplaceState,
    /// ISO 8601.
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_basis: Option<FetchedBasis>,
    #[serde(skip_serializing_if = "is_false")]
    pub default: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<AutoUpdate>,
    pub layer: MarketplaceLayer,
    /// Copilot: whether its CLI's list (asked for) names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_listed: Option<bool>,
    #[serde(skip_serializing_if = "is_false")]
    pub removable: bool,
    /// Why it cannot be removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Text>,
    /// How to take it out by hand, where there is no command for it (shown
    /// under the reason).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_hand: Option<Text>,
    /// A command to run yourself (never translated; one PowerShell runs,
    /// with `$HOME` instead of `~`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    /// What to watch out for with `manual` (shown under it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caution: Option<Text>,
    /// Problems and notes about this row (without its name in front).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Text>,
    /// For the plans only.
    #[serde(skip)]
    pub facts: MarketFacts,
}

/// A form of source the add form takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AddForm {
    OwnerRepo,
    Https,
    Folder,
    /// Claude Code only.
    JsonFile,
}

/// Whether acm can add a marketplace to a harness, and in which forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceAdd {
    pub can: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Text>,
    /// A command to run yourself (never translated).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    pub forms: Vec<AddForm>,
}

/// The last answer of Copilot's own list (asked for, kept 10 minutes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliListInfo {
    /// ISO 8601.
    pub ran_at: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub id: SourceId,
    pub name: String,
    pub kind: MarketKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessId>,
    pub state: SourceState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// ISO 8601: the oldest copy among the catalogs of this source.
    pub fetched_at: Option<String>,
    pub count: usize,
    /// Marketplaces / repositories read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub catalogs: Vec<String>,
    /// Problems and notes, already worded for the UI.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limited: Option<Limited>,
    /// The marketplaces of the harness, one row each (the plugin sources
    /// only; stage M). The sentences of `messages` stay as they are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markets: Vec<Marketplace>,
    /// Whether acm can add a marketplace there (the plugin sources only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<MarketplaceAdd>,
    /// Copilot's own list, when it was asked for in the last 10 minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_list: Option<CliListInfo>,
    /// Notes about the harness as a whole (what acm cannot list there);
    /// they are in `messages` too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Text>,
    /// Whether the harness was found (the plugin sources only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected: Option<bool>,
    /// The harness's CLI, when it can be used (the plugin sources only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli: Option<MarketCli>,
}

/// The CLI a marketplace's plan would run (`~` form, never translated).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketCli {
    pub resolved: String,
    /// The program that runs `resolved` when that is another one
    /// (`node.exe` for an npm shim).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
}

/// `GET /api/market` and `POST /api/market/refresh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketResponse {
    pub sources: Vec<SourceStatus>,
    pub items: Vec<MarketItem>,
}

/// `GET /api/market/items/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketDetail {
    pub id: String,
    /// The full description (skills: from the SKILL.md frontmatter).
    pub description: String,
    /// File the text came from (`SKILL.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Plain text (never HTML), cut at 64 KB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub truncated: bool,
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Why the detail could not be fetched (the item itself is still shown).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
}
