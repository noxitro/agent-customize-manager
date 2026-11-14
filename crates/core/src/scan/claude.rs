//! Claude Code: settings, MCP servers (`~/.claude.json`, project `.mcp.json`)
//! and plugins (`~/.claude/plugins/installed_plugins.json`).
//!
//! `~/.claude.json` also holds account data. It is deserialised into a struct
//! that only has the MCP fields below; everything else is skipped by serde and
//! never stored, logged or returned.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::Ctx;
use crate::model::{HarnessId, Scope};

const H: HarnessId = HarnessId::Claude;

#[derive(Deserialize)]
struct ClaudeJson {
    #[serde(rename = "mcpServers")]
    mcp_servers: Option<Value>,
    projects: Option<BTreeMap<String, Project>>,
}

/// `projects[<path>]`: only the MCP-related keys.
#[derive(Deserialize)]
struct Project {
    #[serde(rename = "mcpServers")]
    mcp_servers: Option<Value>,
    /// Opt-out list for servers in this project (documented in Claude Code's MCP docs).
    #[serde(rename = "disabledMcpServers")]
    disabled_mcp_servers: Option<Value>,
    /// Rejected / approved servers of the project's `.mcp.json` (the
    /// interactive prompt's record; present on the real file).
    #[serde(rename = "disabledMcpjsonServers")]
    disabled_mcpjson_servers: Option<Value>,
    #[serde(rename = "enabledMcpjsonServers")]
    enabled_mcpjson_servers: Option<Value>,
    #[serde(rename = "enableAllProjectMcpServers")]
    enable_all_project_mcp_servers: Option<Value>,
}

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "enabledPlugins")]
    enabled_plugins: Option<Value>,
    #[serde(rename = "skillOverrides")]
    skill_overrides: Option<Value>,
    /// `.mcp.json` approvals (documented settings keys).
    #[serde(rename = "enabledMcpjsonServers")]
    enabled_mcpjson_servers: Option<Value>,
    #[serde(rename = "disabledMcpjsonServers")]
    disabled_mcpjson_servers: Option<Value>,
    #[serde(rename = "enableAllProjectMcpServers")]
    enable_all_project_mcp_servers: Option<Value>,
}

/// `.mcp.json` approvals from `~/.claude/settings.json`.
#[derive(Debug, Default)]
pub(super) struct McpjsonApprovals {
    approved: Vec<String>,
    rejected: Vec<String>,
    approve_all: bool,
}

#[derive(Deserialize)]
struct McpJson {
    #[serde(rename = "mcpServers")]
    mcp_servers: Option<Value>,
}

fn string_set(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl Ctx<'_> {
    pub(super) fn load_claude_settings(&mut self) {
        let path = self.paths.claude_settings();
        let Some(s) = self.read_json::<Settings>(H, &path, false) else {
            return;
        };
        if let Some(map) = s.skill_overrides.as_ref().and_then(Value::as_object) {
            for (k, v) in map {
                if let Some(v) = v.as_str() {
                    self.claude_skill_overrides.insert(k.clone(), v.to_string());
                }
            }
        }
        self.claude_mcpjson = McpjsonApprovals {
            approved: string_set(s.enabled_mcpjson_servers.as_ref()),
            rejected: string_set(s.disabled_mcpjson_servers.as_ref()),
            approve_all: s
                .enable_all_project_mcp_servers
                .as_ref()
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        self.claude_enabled_plugins = s
            .enabled_plugins
            .as_ref()
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?)))
                    .collect()
            })
            .unwrap_or_default();
    }

    pub(super) fn scan_claude_mcp(&mut self) {
        let path = self.paths.claude_json();
        let Some(cfg) = self.read_json::<ClaudeJson>(H, &path, false) else {
            return;
        };
        self.push_mcp_map(
            H,
            cfg.mcp_servers.as_ref(),
            "mcpServers",
            Scope::User,
            None,
            &path,
            &|_| Some(true),
        );
        for (project_key, project) in cfg.projects.unwrap_or_default() {
            let dir = PathBuf::from(&project_key);
            if !dir.is_absolute() {
                continue;
            }
            let disabled = string_set(project.disabled_mcp_servers.as_ref());
            self.push_mcp_map(
                H,
                project.mcp_servers.as_ref(),
                "projects[].mcpServers",
                Scope::Local,
                Some(&dir),
                &path,
                &|n| Some(!disabled.iter().any(|d| d == n)),
            );
            let mcp_json = dir.join(".mcp.json");
            if !mcp_json.is_file() {
                continue;
            }
            // Claude Code connects to a `.mcp.json` server only once it is
            // approved; a rejection anywhere wins. Approvals in the project's
            // own `.claude/settings*.json` are not read in P2a, so a server
            // with no record here is "unknown" (null), not "on".
            let mut rejected = string_set(project.disabled_mcpjson_servers.as_ref());
            rejected.extend(self.claude_mcpjson.rejected.iter().cloned());
            let mut approved = string_set(project.enabled_mcpjson_servers.as_ref());
            approved.extend(self.claude_mcpjson.approved.iter().cloned());
            let approve_all = self.claude_mcpjson.approve_all
                || project
                    .enable_all_project_mcp_servers
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            if let Some(file) = self.read_json::<McpJson>(H, &mcp_json, false) {
                self.push_mcp_map(
                    H,
                    file.mcp_servers.as_ref(),
                    "mcpServers",
                    Scope::Project,
                    Some(&dir),
                    &mcp_json,
                    &|n| {
                        if rejected.iter().any(|d| d == n) {
                            Some(false)
                        } else if approve_all || approved.iter().any(|d| d == n) {
                            Some(true)
                        } else {
                            None
                        }
                    },
                );
            }
        }
    }

    /// `installLocation` of each marketplace in `known_marketplaces.json`.
    fn claude_marketplaces(&mut self) -> HashMap<String, PathBuf> {
        let path = self.paths.claude_known_marketplaces();
        let Some(v) = self.read_json::<Value>(H, &path, false) else {
            return HashMap::new();
        };
        v.as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(k, e)| {
                        let loc = e.get("installLocation")?.as_str()?;
                        Some((k.clone(), PathBuf::from(loc)))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Plugin descriptions listed in a marketplace's `marketplace.json`.
    fn marketplace_descriptions(&mut self, location: &Path) -> HashMap<String, String> {
        let file = location.join(".claude-plugin").join("marketplace.json");
        // A marketplace without the file is normal; a broken one is reported.
        let Some(v) = self.read_json::<Value>(H, &file, false) else {
            return HashMap::new();
        };
        v.get("plugins")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        let name = p.get("name")?.as_str()?;
                        let desc = p.get("description")?.as_str()?;
                        Some((name.to_string(), desc.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn scan_claude_plugins(&mut self) {
        let path = self.paths.claude_installed_plugins();
        let Some(v) = self.read_json::<Value>(H, &path, false) else {
            return;
        };
        let Some(plugins) = v.get("plugins").and_then(Value::as_object) else {
            let msg = format!(
                "{} を読めませんでした(形式が想定と違います)",
                self.display.path(&path)
            );
            self.error(H, msg);
            return;
        };
        let marketplaces = self.claude_marketplaces();
        let mut market_desc: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (key, entries) in plugins {
            let (name, market) = match key.rsplit_once('@') {
                Some((n, m)) => (n.to_string(), Some(m.to_string())),
                None => (key.clone(), None),
            };
            // v2: a list of installs; older files: a single object.
            let list: Vec<&Value> = match entries {
                Value::Array(a) => a.iter().collect(),
                Value::Object(_) => vec![entries],
                _ => Vec::new(),
            };
            for e in list {
                let scope = match e.get("scope").and_then(Value::as_str) {
                    Some("project") => Scope::Project,
                    Some("local") => Scope::Local,
                    _ => Scope::User,
                };
                let project = e
                    .get("projectPath")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                let Some(install) = e
                    .get("installPath")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                else {
                    let msg = format!(
                        "{} の「{key}」に installPath がありません",
                        self.display.path(&path)
                    );
                    self.error(H, msg);
                    continue;
                };
                // Project/local installs are enabled in that project's settings,
                // which P2a does not read.
                let enabled = if scope == Scope::User {
                    self.claude_enabled_plugins.get(key).copied()
                } else {
                    None
                };
                let manifest = install.join(".claude-plugin").join("plugin.json");
                let (found, warnings) = self.manifest_description(&[manifest]);
                let mut description = found.map(|(d, _, _)| d).unwrap_or_default();
                if description.is_empty()
                    && let Some(m) = &market
                    && let Some(loc) = marketplaces.get(m).cloned()
                {
                    if !market_desc.contains_key(m) {
                        let d = self.marketplace_descriptions(&loc);
                        market_desc.insert(m.clone(), d);
                    }
                    description = market_desc[m].get(&name).cloned().unwrap_or_default();
                }
                let updated_at = e
                    .get("lastUpdated")
                    .or_else(|| e.get("installedAt"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let at = self.push_plugin(
                    H,
                    &name,
                    key,
                    market.as_deref(),
                    description,
                    scope,
                    project.as_deref(),
                    &install,
                    enabled,
                    updated_at,
                );
                self.assets[at].warnings.extend(warnings);
                self.scan_plugin_contents(H, &install, &name, enabled, scope, ".md", true);
            }
        }
    }
}
