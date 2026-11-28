//! Codex: `$CODEX_HOME/config.toml` (MCP servers, plugins and their switches,
//! skill switches), skills (`$CODEX_HOME/skills`, deprecated but still read,
//! and the shared `~/.agents/skills`), custom prompts (`prompts/*.md`, kind
//! `command`), custom agents (`agents/*.toml`) and the plugin cache
//! (`plugins/cache/<marketplace>/<plugin>/<version>/`).
//!
//! `config.toml` also holds OAuth client secrets, header values and the like.
//! It is parsed in memory and only the shape of each server leaves this
//! module ([`super::mcp`]). `$CODEX_HOME/auth.json` is on the deny-list.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Ctx, Extra, Layout, Role, mcp, util};
use crate::model::{HarnessId, Kind, McpForm, Scope, Source};
use crate::safefs::normalize;
use crate::text;
use crate::text::Text;

const H: HarnessId = HarnessId::Codex;

/// `[[skills.config]]`: enable or disable skills by name or `SKILL.md` path.
#[derive(Debug, Clone)]
struct SkillRule {
    name: Option<String>,
    /// Normalised absolute path of one `SKILL.md`.
    path: Option<String>,
    enabled: bool,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    skill_rules: Vec<SkillRule>,
}

impl State {
    /// The last matching rule wins (documented). No rule: on.
    pub(crate) fn skill_enabled(&self, names: &[String], files: &[String]) -> Option<bool> {
        let hit = self.skill_rules.iter().rev().find(|r| {
            r.name.as_ref().is_some_and(|n| names.contains(n))
                || r.path.as_ref().is_some_and(|p| files.contains(p))
        });
        Some(hit.is_none_or(|r| r.enabled))
    }
}

/// `true` for a single, plain folder name: no separators, no drive, no `..`.
fn is_path_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.contains("..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}

/// `env_vars` entries are names, or tables with a `name`.
fn env_var_names(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| match e {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o.get("name").and_then(Value::as_str).map(str::to_string),
            _ => None,
        })
        .collect()
}

/// One `[mcp_servers.<name>]` table → its shape. Value-like fields (`args`,
/// `env`, `http_headers`, `env_http_headers`, `bearer_token_env_var`,
/// `oauth`, `http_headers_helper`) contribute names and counts only.
fn shape(entry: &Value) -> Option<mcp::Shape<'_>> {
    let obj = entry.as_object()?;
    let mut env_keys = mcp::keys(obj.get("env"));
    env_keys.extend(env_var_names(obj.get("env_vars")));
    let mut header_keys = mcp::keys(obj.get("http_headers"));
    header_keys.extend(mcp::keys(obj.get("env_http_headers")));
    if obj.get("bearer_token_env_var").is_some() {
        header_keys.push("Authorization".into());
    }
    Some(mcp::Shape {
        kind: None,
        command: obj
            .get("command")
            .and_then(Value::as_str)
            .map(mcp::Command::Program),
        arg_count: obj.get("args").and_then(Value::as_array).map(Vec::len),
        url: obj.get("url").and_then(Value::as_str),
        env_keys,
        header_keys,
    })
}

impl State {
    /// The skill switches of a parsed `config.toml`.
    pub(crate) fn from_config(cfg: &Value) -> Self {
        let rules = cfg
            .get("skills")
            .and_then(|s| s.get("config"))
            .and_then(Value::as_array);
        let mut out = State::default();
        for r in rules.into_iter().flatten() {
            let s = |k: &str| r.get(k).and_then(Value::as_str);
            out.skill_rules.push(SkillRule {
                name: s("name").map(str::to_string),
                path: s("path").map(|p| normalize(Path::new(p))),
                enabled: r.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            });
        }
        out
    }
}

impl Ctx<'_> {
    /// Parses `config.toml` once and collects the skill switches.
    pub(super) fn load_codex_config(&mut self) -> Option<Value> {
        let path = self.paths.codex_config();
        let cfg = self.read_toml(H, &path)?;
        self.codex = State::from_config(&cfg);
        Some(cfg)
    }

    /// Skills, prompts and agents under `$CODEX_HOME`.
    pub(super) fn scan_codex_files(&mut self) {
        if !self.detected(H) {
            return;
        }
        let own = [(H, Role::Own)];
        // Hidden folders (`skills/.system`: skills bundled with Codex) are skipped.
        self.scan_dir(
            Kind::Skill,
            &self.paths.codex_skills(),
            Layout::Skills,
            &own,
            H,
            &Extra {
                nested: own.to_vec(),
                ..Extra::default()
            },
        );
        self.scan_dir(
            Kind::Command,
            &self.paths.codex_prompts(),
            Layout::Files(".md"),
            &own,
            H,
            &Extra::default(),
        );
        self.scan_dir(
            Kind::Agent,
            &self.paths.codex_agents(),
            Layout::Files(".toml"),
            &own,
            H,
            &Extra::default(),
        );
    }

    pub(super) fn scan_codex_mcp(&mut self, cfg: &Value) {
        let path = self.paths.codex_config();
        let Some(servers) = cfg.get("mcp_servers") else {
            return;
        };
        let Some(map) = servers.as_object() else {
            let msg = super::unexpected_key(&self.display.path(&path), "mcp_servers");
            self.error(H, msg);
            return;
        };
        for (name, entry) in map {
            let enabled = Some(entry.get("enabled").and_then(Value::as_bool) != Some(false));
            self.push_mcp_shape(
                H,
                McpForm::Codex,
                name,
                shape(entry),
                String::new(),
                Scope::User,
                None,
                &path,
                enabled,
            );
        }
    }

    /// The newest version folder of a cached plugin (latest modification time,
    /// then the highest name).
    fn codex_plugin_dir(&mut self, market: &str, name: &str) -> Option<PathBuf> {
        let base = self.paths.codex_plugin_cache().join(market).join(name);
        self.subdirs(H, &base)
            .into_iter()
            .max_by_key(|(n, p)| {
                let t = std::fs::metadata(p).and_then(|m| m.modified()).ok();
                (t, n.clone())
            })
            .map(|(_, p)| p)
    }

    /// `[plugins."<name>@<marketplace>"]` with their `enabled` switch, plus
    /// cached plugins that `config.toml` does not mention (state unknown).
    pub(super) fn scan_codex_plugins(&mut self, cfg: &Value) {
        let config = self.paths.codex_config();
        let mut listed: Vec<(String, String)> = Vec::new();
        match cfg.get("plugins") {
            None => {}
            Some(Value::Object(map)) => {
                for (key, entry) in map {
                    let (name, market) = match key.rsplit_once('@') {
                        Some((n, m)) if !n.is_empty() && !m.is_empty() => (n, m),
                        _ => {
                            let p = self.display.path(&config);
                            let msg = text!(
                                "{p} の plugins「{key}」は「名前@marketplace」の形ではありません",
                                "The plugins entry “{key}” in {p} is not of the form “name@marketplace”",
                                p = p,
                                key = key,
                            );
                            self.error(H, msg);
                            continue;
                        }
                    };
                    let enabled = entry.get("enabled").and_then(Value::as_bool);
                    listed.push((market.to_lowercase(), name.to_lowercase()));
                    self.push_codex_plugin(name, market, key, enabled, Vec::new());
                }
            }
            Some(_) => {
                let msg = super::unexpected_key(&self.display.path(&config), "plugins");
                self.error(H, msg);
            }
        }
        let cache = self.paths.codex_plugin_cache();
        for (market, market_dir) in self.subdirs(H, &cache) {
            for (name, _) in self.subdirs(H, &market_dir) {
                if listed.contains(&(market.to_lowercase(), name.to_lowercase())) {
                    continue;
                }
                let key = format!("{name}@{market}");
                let p = self.display.path(&config);
                let note = text!(
                    "{p} に記録がないため、有効かどうか分かりません",
                    "{p} has no record of it, so acm cannot tell whether it is enabled",
                    p = p,
                );
                self.push_codex_plugin(&name, &market, &key, None, vec![note]);
            }
        }
    }

    fn push_codex_plugin(
        &mut self,
        name: &str,
        market: &str,
        key: &str,
        enabled: Option<bool>,
        mut warnings: Vec<Text>,
    ) {
        // Names come from config.toml: never let them leave the cache folder.
        let usable = is_path_segment(name) && is_path_segment(market);
        let dir = if usable {
            self.codex_plugin_dir(market, name)
        } else {
            warnings.push(text!(
                "名前か marketplace に区切り文字(/ \\ : ..)が含まれるため、プラグインのファイルを探していません",
                "The name or the marketplace holds a separator (/ \\ : ..), so acm did not look for the plugin’s files"
            ));
            None
        };
        let (manifest, manifest_warnings) = match &dir {
            Some(d) => self.manifest_description(&[d.join(".codex-plugin").join("plugin.json")]),
            None => (None, Vec::new()),
        };
        warnings.extend(manifest_warnings);
        if dir.is_none() && usable {
            warnings.push(text!(
                "プラグインのファイル(キャッシュ)が見つかりません",
                "The plugin’s files (in the cache) were not found"
            ));
        }
        let (description, updated_at) = match &manifest {
            Some((d, _, file)) => (d.clone(), util::mtime(file)),
            None => (String::new(), dir.as_deref().and_then(util::mtime)),
        };
        let shown_dir = match (&dir, usable) {
            (Some(d), _) => d.clone(),
            (None, true) => self.paths.codex_plugin_cache().join(market).join(name),
            (None, false) => self.paths.codex_config(),
        };
        let at = self.push_plugin(
            H,
            name,
            key,
            Some(market),
            description,
            Scope::User,
            None,
            &shown_dir,
            enabled,
            updated_at,
        );
        self.assets[at].warnings.extend(warnings);
        if let Some(d) = dir {
            let readers = [(H, Role::Plugin)];
            self.scan_dir(
                Kind::Skill,
                &d.join("skills"),
                Layout::Skills,
                &readers,
                H,
                &Extra {
                    source: Some(Source::plugin(name)),
                    plugin_enabled: enabled,
                    scope: Some(Scope::User),
                    nested: readers.to_vec(),
                    ..Extra::default()
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn server_shape_masks_values() {
        let none = |_: &str| false;
        let v = json!({
            "command": "C:\\Program Files\\SECRET dir\\node.exe",
            "args": ["--token", "SECRET"],
            "env": {"API_KEY": "SECRET"},
            "env_vars": ["PASS_THROUGH", {"name": "REMOTE_VAR", "source": "remote"}],
            "oauth": {"client_secret": "SECRET"}
        });
        let s = shape(&v).unwrap().summary("~/.codex/config.toml", &none);
        assert_eq!(s.transport, crate::model::Transport::Stdio);
        assert_eq!(s.command.as_deref(), Some("node.exe"));
        assert_eq!(s.arg_count, Some(2));
        assert_eq!(
            s.env_keys,
            Some(vec![
                "API_KEY".into(),
                "PASS_THROUGH".into(),
                "REMOTE_VAR".into()
            ])
        );
        let v = json!({
            "url": "https://u:SECRET@h/mcp?key=SECRET",
            "bearer_token_env_var": "SECRET_VAR",
            "http_headers": {"X-Api": "SECRET"},
            "env_http_headers": {"X-Env": "SECRET_VAR2"},
            "http_headers_helper": "SECRET-cmd"
        });
        let s = shape(&v).unwrap().summary("f", &none);
        assert_eq!(s.transport, crate::model::Transport::Http);
        assert_eq!(s.url.as_deref(), Some("https://h/mcp?…"));
        assert_eq!(
            s.header_keys,
            Some(vec!["Authorization".into(), "X-Api".into(), "X-Env".into()])
        );
        assert!(!serde_json::to_string(&s).unwrap().contains("SECRET"));
    }

    #[test]
    fn path_segments() {
        for ok in ["cx-plugin", "openai-bundled", "a.b", "name with space"] {
            assert!(is_path_segment(ok), "{ok}");
        }
        for bad in [
            "", ".", "..", r"..\..\X", "../X", "a/b", r"a\b", "C:x", "a..b", "a\u{0}b",
        ] {
            assert!(!is_path_segment(bad), "{bad:?}");
        }
    }

    #[test]
    fn skill_rules_last_wins() {
        let s = State {
            skill_rules: vec![
                SkillRule {
                    name: Some("a".into()),
                    path: None,
                    enabled: false,
                },
                SkillRule {
                    name: None,
                    path: Some(normalize(Path::new(r"C:\s\a\SKILL.md"))),
                    enabled: true,
                },
            ],
        };
        let names = vec!["a".to_string()];
        assert_eq!(s.skill_enabled(&names, &[]), Some(false));
        assert_eq!(
            s.skill_enabled(&names, &[normalize(Path::new(r"c:\S\a\SKILL.md"))]),
            Some(true)
        );
        assert_eq!(s.skill_enabled(&["b".to_string()], &[]), Some(true));
    }
}
