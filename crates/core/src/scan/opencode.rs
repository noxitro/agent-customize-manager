//! OpenCode: the global config (`~/.config/opencode/opencode.json` and
//! `opencode.jsonc`, JSONC), its MCP servers and plugins, and the agent,
//! command, skill and plugin folders next to it.
//!
//! Both config formats are read. V1 (the installed 1.x) puts servers directly
//! under `mcp` with `enabled`, and skill permissions under `permission.skill`;
//! V2 uses `mcp.servers` with `disabled`, and an ordered `permissions` array.
//! Folders: `{agent,agents}/**/*.md`, `{mode,modes}/*.md` (primary agents),
//! `{command,commands}/**/*.md`, `{skill,skills}/**/SKILL.md`,
//! `{plugin,plugins}/*.{ts,js}`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{Ctx, Extra, Layout, Role, mcp, util, wildcard};
use crate::model::{HarnessId, Kind, McpForm, Scope};

const H: HarnessId = HarnessId::Opencode;

/// The keys acm reads; everything else (providers, keys) is skipped by serde.
#[derive(Deserialize, Default)]
pub(crate) struct Config {
    mcp: Option<Value>,
    /// V1: `{tool: effect | {pattern: effect}}`, or one effect for everything.
    permission: Option<Value>,
    /// V2: `[{action, resource, effect}]`.
    permissions: Option<Value>,
    /// V1 agents (`disable`) and the deprecated `mode` map.
    agent: Option<Value>,
    mode: Option<Value>,
    /// V2 agents (`disabled`).
    agents: Option<Value>,
    /// V1 npm / file plugins.
    plugin: Option<Value>,
}

/// Switches collected from every config file, in load order.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// V1 `permission.skill` rules: (pattern, effect).
    v1_skill: Vec<(String, String)>,
    /// V2 `permissions` rules for skills: (pattern, effect).
    v2_skill: Vec<(String, String)>,
    /// `true` = switched off. A later file wins.
    agents_off: HashMap<String, bool>,
}

impl State {
    fn effect(rules: &[(String, String)], name: &str) -> Option<String> {
        rules
            .iter()
            .rev()
            .find(|(pattern, _)| wildcard(pattern, name))
            .map(|(_, e)| e.to_ascii_lowercase())
    }

    /// `deny` hides a skill and refuses to load it; `ask` still lists it. The
    /// last matching rule wins (documented for V2; the same order is assumed
    /// for V1). A valid V2 rule takes precedence over V1.
    pub(crate) fn skill_denied(&self, names: &[String]) -> bool {
        names.iter().any(|n| {
            Self::effect(&self.v2_skill, n)
                .or_else(|| Self::effect(&self.v1_skill, n))
                .is_some_and(|e| e == "deny")
        })
    }

    pub(crate) fn agent_disabled(&self, names: &[String]) -> bool {
        names
            .iter()
            .any(|n| self.agents_off.get(n).copied().unwrap_or(false))
    }

    pub(crate) fn absorb(&mut self, cfg: &Config) {
        // Rules are kept in the order they are written (`serde_json` is built
        // with `preserve_order`), because the last matching rule wins.
        match cfg.permission.as_ref() {
            // One effect for every tool.
            Some(Value::String(e)) => self.v1_skill.push(("*".into(), e.clone())),
            Some(Value::Object(map)) => {
                for (tool, value) in map {
                    match (tool.as_str(), value) {
                        // `"*"` covers every tool, the skill tool included.
                        ("*" | "skill", Value::String(e)) => {
                            self.v1_skill.push(("*".into(), e.clone()));
                        }
                        ("skill", Value::Object(rules)) => {
                            for (pattern, e) in rules {
                                if let Some(e) = e.as_str() {
                                    self.v1_skill.push((pattern.clone(), e.to_string()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        for rule in cfg
            .permissions
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let s = |k: &str| rule.get(k).and_then(Value::as_str);
            let (Some(action), Some(effect)) = (s("action"), s("effect")) else {
                continue;
            };
            if action == "skill" || action == "*" {
                let resource = s("resource").unwrap_or("*");
                self.v2_skill
                    .push((resource.to_string(), effect.to_string()));
            }
        }
        for (map, key) in [
            (&cfg.agent, "disable"),
            (&cfg.mode, "disable"),
            (&cfg.agents, "disabled"),
        ] {
            for (name, a) in map
                .as_ref()
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                if let Some(off) = a.get(key).and_then(Value::as_bool) {
                    self.agents_off.insert(name.clone(), off);
                }
            }
        }
    }
}

/// `true` for an object that looks like a server entry of either format.
fn is_server(v: &Value) -> bool {
    v.as_object().is_some_and(|o| {
        o.contains_key("type") || o.contains_key("command") || o.contains_key("url")
    })
}

/// One OpenCode server → its shape. `command` is an array (program and its
/// arguments); `environment` holds the variables.
fn shape(entry: &Value) -> Option<mcp::Shape<'_>> {
    let obj = entry.as_object()?;
    let (command, arg_count) = match obj.get("command") {
        Some(Value::Array(argv)) => (
            argv.first()
                .and_then(Value::as_str)
                .map(mcp::Command::Program),
            Some(argv.len().saturating_sub(1)),
        ),
        Some(Value::String(line)) => (
            Some(mcp::Command::Line(line.as_str())),
            obj.get("args").and_then(Value::as_array).map(Vec::len),
        ),
        _ => (None, None),
    };
    let mut env_keys = mcp::keys(obj.get("environment"));
    env_keys.extend(mcp::keys(obj.get("env")));
    Some(mcp::Shape {
        kind: obj.get("type").and_then(Value::as_str),
        command,
        arg_count,
        url: obj.get("url").and_then(Value::as_str),
        env_keys,
        header_keys: mcp::keys(obj.get("headers")),
    })
}

/// V1 `enabled: false` or V2 `disabled: true` switch a server off.
fn server_enabled(entry: &Value) -> bool {
    entry.get("enabled").and_then(Value::as_bool) != Some(false)
        && entry.get("disabled").and_then(Value::as_bool) != Some(true)
}

/// A plugin spec that is safe to show: URLs lose user info and query.
///
/// The URL may start anywhere (`alias@git+https://token@host/r.git`): the
/// text before its scheme is kept and the URL from the scheme on is masked.
fn plugin_label(spec: &str) -> String {
    let Some(sep) = spec.find("://") else {
        return spec.to_string();
    };
    // Walk back over the scheme (`git+https`).
    let start = spec[..sep]
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
        .map_or(0, |i| i + 1);
    format!("{}{}", &spec[..start], mcp::mask_url(&spec[start..]))
}

impl Ctx<'_> {
    /// Reads every global config file that exists (load order) and collects
    /// its switches. Returns the parsed files for [`Ctx::scan_opencode_config`].
    pub(super) fn load_opencode_configs(&mut self) -> Vec<(PathBuf, Config)> {
        let mut out = Vec::new();
        for path in self.paths.opencode_configs() {
            if let Some(cfg) = self.read_json::<Config>(H, &path, true) {
                self.opencode.absorb(&cfg);
                out.push((path, cfg));
            }
        }
        out
    }

    /// Agents, commands, skills and plugin files under `~/.config/opencode`.
    pub(super) fn scan_opencode_files(&mut self) {
        if !self.detected(H) {
            return;
        }
        let dir = self.paths.opencode_dir();
        let own = [(H, Role::Own)];
        for sub in ["agent", "agents"] {
            self.scan_dir(
                Kind::Agent,
                &dir.join(sub),
                Layout::Commands,
                &own,
                H,
                &Extra::default(),
            );
        }
        for sub in ["mode", "modes"] {
            self.scan_dir(
                Kind::Agent,
                &dir.join(sub),
                Layout::Files(".md"),
                &own,
                H,
                &Extra::default(),
            );
        }
        for sub in ["command", "commands"] {
            self.scan_dir(
                Kind::Command,
                &dir.join(sub),
                Layout::Commands,
                &own,
                H,
                &Extra::default(),
            );
        }
        for sub in ["skill", "skills"] {
            self.scan_dir(
                Kind::Skill,
                &dir.join(sub),
                Layout::Skills,
                &own,
                H,
                &Extra {
                    nested: own.to_vec(),
                    ..Extra::default()
                },
            );
        }
        for sub in ["plugin", "plugins"] {
            self.scan_opencode_plugin_files(&dir.join(sub));
        }
    }

    /// `<dir>/*.{ts,js}`: local plugins, loaded at start-up (no switch).
    fn scan_opencode_plugin_files(&mut self, dir: &Path) {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {
                let msg = format!("{} を読めませんでした", self.display.path(dir));
                self.error(H, msg);
                return;
            }
        };
        let mut files: Vec<(String, PathBuf)> = rd
            .filter_map(Result::ok)
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| !n.starts_with('.'))
            .collect();
        files.sort();
        for (file_name, path) in files {
            let lower = file_name.to_ascii_lowercase();
            let Some(stem) = [".ts", ".js"].iter().find_map(|ext| {
                lower
                    .ends_with(ext)
                    .then(|| &file_name[..file_name.len() - 3])
            }) else {
                continue;
            };
            if stem.is_empty() || !path.is_file() {
                continue;
            }
            let key = format!("file:{}", self.display.path(&path).to_lowercase());
            self.push_plugin(
                H,
                stem,
                &key,
                None,
                String::new(),
                Scope::User,
                None,
                &path,
                Some(true),
                util::mtime(&path),
            );
        }
    }

    /// MCP servers and npm plugins of the global config files.
    pub(super) fn scan_opencode_config(&mut self, configs: &[(PathBuf, Config)]) {
        for (path, cfg) in configs {
            if let Some(m) = &cfg.mcp {
                self.scan_opencode_mcp(path, m);
            }
            match &cfg.plugin {
                None => {}
                Some(Value::Array(list)) => {
                    for spec in list {
                        let Some(spec) = spec.as_str().map(str::trim).filter(|s| !s.is_empty())
                        else {
                            let msg = format!(
                                "{} の plugin に文字列でない項目があります",
                                self.display.path(path)
                            );
                            self.error(H, msg);
                            continue;
                        };
                        let label = plugin_label(spec);
                        let key = format!("npm:{}", label.to_lowercase());
                        self.push_plugin(
                            H,
                            &label,
                            &key,
                            None,
                            String::new(),
                            Scope::User,
                            None,
                            path,
                            Some(true),
                            None,
                        );
                    }
                }
                Some(_) => {
                    let msg = format!(
                        "{} の plugin を読めませんでした(形式が想定と違います)",
                        self.display.path(path)
                    );
                    self.error(H, msg);
                }
            }
        }
    }

    fn scan_opencode_mcp(&mut self, path: &Path, m: &Value) {
        let Some(obj) = m.as_object() else {
            let msg = format!(
                "{} の mcp を読めませんでした(形式が想定と違います)",
                self.display.path(path)
            );
            self.error(H, msg);
            return;
        };
        let mut entries: Vec<(&String, &Value, McpForm)> = Vec::new();
        // V2: `mcp.servers.<name>`. A V1 server that happens to be named
        // `servers` has a `type` (or a command / URL) of its own.
        let v2 = obj
            .get("servers")
            .filter(|v| v.is_object() && !is_server(v));
        if let Some(servers) = v2.and_then(Value::as_object) {
            entries.extend(servers.iter().map(|(n, v)| (n, v, McpForm::OpencodeV2)));
        }
        for (name, v) in obj {
            if v2.is_some() && name == "servers" {
                continue;
            }
            if is_server(v) {
                entries.push((name, v, McpForm::OpencodeV1));
            } else if v.is_object() {
                let msg = format!(
                    "{} の MCP サーバー「{name}」の設定が想定と違う形式です",
                    self.display.path(path)
                );
                self.error(H, msg);
            }
            // Scalars are format-wide settings, not servers.
        }
        for (name, entry, form) in entries {
            let enabled = Some(server_enabled(entry));
            self.push_mcp_shape(
                H,
                form,
                name,
                shape(entry),
                String::new(),
                Scope::User,
                None,
                path,
                enabled,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn skill_permissions() {
        let mut s = State::default();
        let cfg: Config = serde_json::from_value(json!({
            "permission": {"*": "allow", "skill": {"*": "allow", "pdf": "deny", "internal-*": "deny"}},
        }))
        .unwrap();
        s.absorb(&cfg);
        let n = |x: &str| vec![x.to_string()];
        assert!(s.skill_denied(&n("pdf")));
        assert!(s.skill_denied(&n("internal-tool")));
        assert!(!s.skill_denied(&n("other")));
        // V2 rules win over V1.
        let cfg: Config = serde_json::from_value(json!({
            "permissions": [
                {"action": "skill", "resource": "*", "effect": "allow"},
                {"action": "bash", "resource": "*", "effect": "deny"},
                {"action": "skill", "resource": "other", "effect": "deny"}
            ]
        }))
        .unwrap();
        s.absorb(&cfg);
        assert!(!s.skill_denied(&n("pdf")), "V2 allow * wins");
        assert!(s.skill_denied(&n("other")));
        // One effect for everything.
        let mut s = State::default();
        s.absorb(&serde_json::from_value(json!({"permission": "deny"})).unwrap());
        assert!(s.skill_denied(&n("x")));
    }

    /// Parses config text the way the scan does (JSONC → value → `Config`).
    fn config(text: &str) -> Config {
        serde_json::from_value(crate::scan::jsonc::parse(text).unwrap()).unwrap()
    }

    /// Rules are evaluated in the order they are written: a later `"*"`
    /// overrides an earlier specific rule (review finding: keys used to be
    /// sorted alphabetically).
    #[test]
    fn v1_rules_follow_the_written_order() {
        let n = |x: &str| vec![x.to_string()];
        let mut s = State::default();
        s.absorb(&config(
            r#"{"permission":{"skill":{"zeta-skill":"allow","*":"deny"}}}"#,
        ));
        assert!(s.skill_denied(&n("zeta-skill")), "later * wins");
        assert!(s.skill_denied(&n("alpha")));

        let mut s = State::default();
        s.absorb(&config(
            r#"{"permission":{"skill":{"*":"deny","zeta-skill":"allow"}}}"#,
        ));
        assert!(
            !s.skill_denied(&n("zeta-skill")),
            "later specific rule wins"
        );
        assert!(s.skill_denied(&n("alpha")));

        // A top-level "*" written after `skill` overrides it; written before,
        // it is overridden.
        let mut s = State::default();
        s.absorb(&config(
            r#"{"permission":{"skill":{"pdf":"allow"},"*":"deny"}}"#,
        ));
        assert!(s.skill_denied(&n("pdf")));
        let mut s = State::default();
        s.absorb(&config(
            r#"{"permission":{"*":"deny","skill":{"pdf":"allow"}}}"#,
        ));
        assert!(!s.skill_denied(&n("pdf")));
        assert!(s.skill_denied(&n("other")));
    }

    /// A URL anywhere in a plugin spec loses its user info and query
    /// (review finding: `alias@URL`).
    #[test]
    fn plugin_specs_never_show_credentials() {
        let cases = [
            (
                "my-plugin@git+https://ghp_XXXX@github.com/o/r.git",
                "my-plugin@git+https://github.com/o/r.git",
            ),
            (
                "p@https://user:PASS@host.example/p.tgz",
                "p@https://host.example/p.tgz",
            ),
            (
                "p@https://host.example/p.tgz?token=SECRET",
                "p@https://host.example/p.tgz?…",
            ),
            ("https://u:SECRET@h/p?x=1", "https://h/p?…"),
            ("oc-npm-plugin@1.2.3", "oc-npm-plugin@1.2.3"),
            ("@scope/pkg@latest", "@scope/pkg@latest"),
        ];
        for (spec, expected) in cases {
            let shown = plugin_label(spec);
            assert_eq!(shown, expected, "{spec}");
            for secret in ["ghp_", "PASS", "SECRET", "user"] {
                assert!(!shown.contains(secret), "{spec} -> {shown}");
            }
        }
    }

    #[test]
    fn agent_switches() {
        let mut s = State::default();
        s.absorb(
            &serde_json::from_value(json!({
                "agent": {"a": {"disable": true}, "b": {"disable": false}},
                "agents": {"c": {"disabled": true}}
            }))
            .unwrap(),
        );
        let n = |x: &str| vec![x.to_string()];
        assert!(s.agent_disabled(&n("a")));
        assert!(!s.agent_disabled(&n("b")));
        assert!(s.agent_disabled(&n("c")));
        assert!(!s.agent_disabled(&n("d")));
    }

    #[test]
    fn server_shapes() {
        let none = |_: &str| false;
        let local = json!({"type": "local", "command": ["npx", "-y", "SECRET-pkg"], "environment": {"K": "SECRET"}, "enabled": false});
        let s = shape(&local).unwrap().summary("f", &none);
        assert_eq!(s.command.as_deref(), Some("npx"));
        assert_eq!(s.arg_count, Some(2));
        assert_eq!(s.env_keys, Some(vec!["K".into()]));
        assert!(!server_enabled(&local));
        assert!(!serde_json::to_string(&s).unwrap().contains("SECRET"));
        let remote = json!({"type": "remote", "url": "https://h/mcp?k=SECRET", "headers": {"X": "SECRET"}, "disabled": true});
        let s = shape(&remote).unwrap().summary("f", &none);
        assert_eq!(s.transport, crate::model::Transport::Http);
        assert_eq!(s.url.as_deref(), Some("https://h/mcp?…"));
        assert!(!server_enabled(&remote));
        assert!(server_enabled(&json!({"type": "local"})));
        assert_eq!(plugin_label("https://u:SECRET@h/p?x=1"), "https://h/p?…");
    }
}
