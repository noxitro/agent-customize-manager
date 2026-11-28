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
use crate::model::{HarnessId, McpForm, Origin, PluginFacts, Scope};
use crate::text;
use crate::text::Text;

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
    /// `deny: ["Agent(name)"]` switches a subagent off (documented).
    permissions: Option<Value>,
}

/// `Agent(<name>)` or the older `Task(<name>)` → `<name>`.
pub(crate) fn denied_agent(rule: &str) -> Option<&str> {
    let inner = rule
        .strip_prefix("Agent(")
        .or_else(|| rule.strip_prefix("Task("))?
        .strip_suffix(')')?;
    (!inner.is_empty() && !inner.contains([',', '(', ')'])).then_some(inner.trim())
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
        let deny = s
            .permissions
            .as_ref()
            .and_then(|p| p.get("deny"))
            .and_then(Value::as_array);
        for rule in deny.into_iter().flatten().filter_map(Value::as_str) {
            if let Some(name) = denied_agent(rule) {
                self.claude_denied_agents.insert(name.to_string());
            }
        }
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
            McpForm::ClaudeUser,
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
                McpForm::ClaudeLocal,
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
            // approved. It is off when `projects[<path>].disabledMcpServers`
            // names it (the `/mcp` switch, which acm writes too), or when a
            // settings file rejects it (`disabledMcpjsonServers` of the user
            // settings, or the project's `.claude/settings.local.json` /
            // `.claude/settings.json`). The same keys under `projects[<path>]`
            // are an older form that Claude Code moves into
            // `settings.local.json` at start-up (measured on 2.1.310). A
            // server with no record is "unknown" (null): it will be asked.
            let mut rejected: Vec<(String, Text)> = Vec::new();
            let mut approved = string_set(project.enabled_mcpjson_servers.as_ref());
            approved.extend(self.claude_mcpjson.approved.iter().cloned());
            let mut approve_all = self.claude_mcpjson.approve_all
                || project
                    .enable_all_project_mcp_servers
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            let shown = self.display.path(&self.paths.claude_settings());
            for n in &self.claude_mcpjson.rejected {
                rejected.push((
                    n.clone(),
                    text!(
                        "ユーザーの設定({shown} の disabledMcpjsonServers)で無効になっています。すべてのプロジェクトに効くため、acm では切り替えません",
                        "Disabled in the user settings (disabledMcpjsonServers in {shown}). That applies to every project, so acm does not switch it",
                        shown = shown,
                    ),
                ));
            }
            for n in string_set(project.disabled_mcpjson_servers.as_ref()) {
                rejected.push((
                    n,
                    text!(
                        "~/.claude.json の旧形式の記録(disabledMcpjsonServers)で無効になっています。Claude Code が次に起動したときにプロジェクトの設定へ移すため、acm では切り替えません",
                        "Disabled by an old-style record in ~/.claude.json (disabledMcpjsonServers). Claude Code moves it to the project settings the next time it starts, so acm does not switch it"
                    ),
                ));
            }
            for name in ["settings.local.json", "settings.json"] {
                let file = dir.join(".claude").join(name);
                let Some(s) = self.read_json::<Settings>(H, &file, false) else {
                    continue;
                };
                let shown = self.display.path(&file);
                for n in string_set(s.disabled_mcpjson_servers.as_ref()) {
                    rejected.push((
                        n,
                        text!(
                            "プロジェクトの設定({shown})で無効になっています。acm はプロジェクトのファイルを書き換えません",
                            "Disabled in the project settings ({shown}). acm does not rewrite the project’s files",
                            shown = shown,
                        ),
                    ));
                }
                approved.extend(string_set(s.enabled_mcpjson_servers.as_ref()));
                approve_all |= s
                    .enable_all_project_mcp_servers
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            }
            if let Some(file) = self.read_json::<McpJson>(H, &mcp_json, false) {
                let first = self.assets.len();
                self.push_mcp_map(
                    H,
                    McpForm::ClaudeMcpJson,
                    file.mcp_servers.as_ref(),
                    "mcpServers",
                    Scope::Project,
                    Some(&dir),
                    &mcp_json,
                    &|n| {
                        if disabled.iter().any(|d| d == n) || rejected.iter().any(|(d, _)| d == n) {
                            Some(false)
                        } else if approve_all || approved.iter().any(|d| d == n) {
                            Some(true)
                        } else {
                            None
                        }
                    },
                );
                for a in &mut self.assets[first..] {
                    if let Origin::Mcp {
                        name,
                        approved: ok,
                        blocked,
                        ..
                    } = &mut a.origin
                    {
                        *ok = approve_all || approved.iter().any(|d| d == name);
                        *blocked = rejected
                            .iter()
                            .find(|(d, _)| d == name)
                            .map(|(_, why)| why.clone());
                    }
                }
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
            let msg = super::unexpected_file(&self.display.path(&path));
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
                    let p = self.display.path(&path);
                    let msg = text!(
                        "{p} の「{key}」に installPath がありません",
                        "“{key}” in {p} has no installPath",
                        p = p,
                        key = key,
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
                // The installed version, for the update checks (P5).
                let text = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
                self.assets[at].upd.plugin = Some(PluginFacts {
                    harness: H,
                    key: key.clone(),
                    scope,
                    version: text("version"),
                    git_commit_sha: text("gitCommitSha"),
                    install_path: Some(install.clone()),
                    marketplace: market.clone(),
                    from_directory: false,
                });
                self.scan_plugin_contents(H, &install, &name, enabled, scope, ".md", true);
            }
        }
    }
}
