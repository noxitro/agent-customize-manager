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

    /// `unknown` without a source, `unchecked` otherwise (checks come in P5).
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
    /// Which official CLIs were found (plugin switches). Never serialised.
    #[serde(skip)]
    pub cli: CliFound,
}

/// The official CLIs as the scan found them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CliFound {
    pub claude: CliState,
    pub copilot: CliState,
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
