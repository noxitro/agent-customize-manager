//! Copilot (CLI / app): settings, MCP servers (`~/.copilot/mcp-config.json`,
//! VS Code's `%APPDATA%/Code/User/mcp.json`) and plugins
//! (`~/.copilot/installed-plugins/<marketplace>/<plugin>/`, `_direct/<plugin>/`).
//!
//! `~/.copilot/config.json` holds authentication state and is never read; the
//! enabled state of plugins comes from `settings.json#enabledPlugins` only.

use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use super::{Ctx, util};
use crate::model::{HarnessId, McpForm, PluginFacts, Scope};
use crate::text::common;

const H: HarnessId = HarnessId::Copilot;

/// Folder of plugins installed without a marketplace.
const DIRECT: &str = "_direct";

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "enabledPlugins")]
    enabled_plugins: Option<Value>,
    #[serde(rename = "disabledSkills")]
    disabled_skills: Option<Value>,
    #[serde(rename = "extraKnownMarketplaces")]
    extra_known_marketplaces: Option<Value>,
}

#[derive(Deserialize)]
struct McpConfig {
    #[serde(rename = "mcpServers")]
    mcp_servers: Option<Value>,
}

#[derive(Deserialize)]
struct VsCodeMcp {
    servers: Option<Value>,
}

impl Ctx<'_> {
    /// Sorted, non-hidden sub-directories of `dir`. Missing → empty; any other
    /// failure is reported.
    pub(super) fn subdirs(
        &mut self,
        h: HarnessId,
        dir: &Path,
    ) -> Vec<(String, std::path::PathBuf)> {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(_) => {
                let msg = common::dir_unreadable(&self.display.path(dir));
                self.error(h, msg);
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for e in rd.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                out.push((name, p));
            } else if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                let msg = common::link_broken(&self.display.path(&p));
                self.error(h, msg);
            }
        }
        out.sort();
        out
    }
}

impl Ctx<'_> {
    pub(super) fn load_copilot_settings(&mut self) {
        let path = self.paths.copilot_settings();
        let Some(s) = self.read_json::<Settings>(H, &path, false) else {
            return;
        };
        if let Some(list) = s.disabled_skills.as_ref().and_then(Value::as_array) {
            self.copilot_disabled_skills = list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
        }
        if let Some(map) = s.enabled_plugins.as_ref().and_then(Value::as_object) {
            self.copilot_enabled_plugins = map
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?)))
                .collect();
        }
        // The folder marketplaces, decided as the marketplace listing does.
        if let Some(m) = &s.extra_known_marketplaces {
            self.copilot_directory_markets = crate::update::plugins::copilot_directory_markets(m)
                .into_iter()
                .collect();
        }
    }

    pub(super) fn scan_copilot_mcp(&mut self) {
        let path = self.paths.copilot_mcp_config();
        if let Some(cfg) = self.read_json::<McpConfig>(H, &path, false) {
            self.push_mcp_map(
                H,
                McpForm::Copilot,
                cfg.mcp_servers.as_ref(),
                "mcpServers",
                Scope::User,
                None,
                &path,
                &|_| Some(true),
            );
        }
    }

    /// VS Code's user `mcp.json` (JSONC, `servers`), read for Copilot.
    pub(super) fn scan_vscode_mcp(&mut self) {
        let path = self.paths.vscode_mcp();
        if let Some(cfg) = self.read_json::<VsCodeMcp>(H, &path, true) {
            self.push_mcp_map(
                H,
                McpForm::VsCode,
                cfg.servers.as_ref(),
                "servers",
                Scope::User,
                None,
                &path,
                &|_| Some(true),
            );
        }
    }

    pub(super) fn scan_copilot_plugins(&mut self) {
        let root = self.paths.copilot_installed_plugins();
        for (market, market_dir) in self.subdirs(H, &root) {
            for (dir_name, dir) in self.subdirs(H, &market_dir) {
                let (manifest, warnings) = self.manifest_description(&[
                    dir.join("plugin.json"),
                    dir.join(".github").join("plugin").join("plugin.json"),
                    dir.join(".claude-plugin").join("plugin.json"),
                ]);
                let (description, name, updated_at, version) = match manifest {
                    Some((d, n, file)) => (
                        d,
                        n.unwrap_or_else(|| dir_name.clone()),
                        util::mtime(&file),
                        self.manifest_version(&file),
                    ),
                    None => (String::new(), dir_name.clone(), util::mtime(&dir), None),
                };
                let direct = market == DIRECT;
                let key = if direct {
                    name.clone()
                } else {
                    format!("{name}@{market}")
                };
                // Absent from settings.json: the state lives in config.json,
                // which acm does not read.
                let enabled = self.copilot_enabled_plugins.get(&key).copied();
                let at = self.push_plugin(
                    H,
                    &name,
                    &key,
                    (!direct).then_some(market.as_str()),
                    description,
                    Scope::User,
                    None,
                    &dir,
                    enabled,
                    updated_at,
                );
                self.assets[at].warnings.extend(warnings);
                // The installed version, for the update checks (P5).
                self.assets[at].upd.plugin = Some(PluginFacts {
                    harness: H,
                    key: key.clone(),
                    scope: Scope::User,
                    version,
                    git_commit_sha: None,
                    install_path: Some(dir.clone()),
                    marketplace: (!direct).then(|| market.clone()),
                    from_directory: !direct && self.copilot_directory_markets.contains(&market),
                });
                self.scan_plugin_contents(H, &dir, &name, enabled, Scope::User, ".agent.md", false);
            }
        }
    }
}
