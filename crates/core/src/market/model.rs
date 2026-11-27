//! Marketplace model. Serialises exactly to the `Market*` types of
//! `ui/src/lib/types.ts` (camelCase JSON).

use serde::Serialize;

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
