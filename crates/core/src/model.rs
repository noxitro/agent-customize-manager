//! Asset model. Serialises exactly to `ui/src/lib/types.ts` (camelCase JSON).

use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Reader {
    pub harness: HarnessId,
    pub via: Via,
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
    pub warnings: Vec<String>,
    /// Absolute file served by the content endpoint. Never serialised.
    #[serde(skip)]
    pub content_path: Option<PathBuf>,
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
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssetsResponse {
    pub assets: Vec<Asset>,
    pub harnesses: Vec<Harness>,
}

/// `GET /api/assets/{id}/content`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssetContent {
    pub file: String,
    pub path: String,
    pub text: String,
    pub truncated: bool,
}
