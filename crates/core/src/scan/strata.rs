//! Strata: the desktop app (local LLMs) and the DeepSeek Harness it bundles.
//!
//! * The DeepSeek Harness reads skills from `$DSH_HOME/skills` and
//!   `~/.agents/skills` (`<name>/SKILL.md`, one level).
//! * The app keeps its data in `$STRATA_HOME` (default `~/.strata`). It starts
//!   its agent with `DSH_HOME=$STRATA_HOME/data/agent/home`, so that folder's
//!   `skills/` is read too. Skills written in the app's Skills page live in
//!   `data/skills/<name>/SKILL.md`; their switches are
//!   `state.json#skillPreferences["my-<name>"].enabled`.
//! * Settings → Tools saves the person's own tool servers (MCP) in
//!   `state.json#agentTools.custom[]` (`kind: "server"`, `address` is a web
//!   address or a program, `args`, `enabled`). `state.json` also holds keys;
//!   only these two keys are deserialised.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::{Ctx, Extra, Layout, Role, mcp, unexpected_key};
use crate::model::{HarnessId, Kind, McpForm, Scope};
use crate::text;

const H: HarnessId = HarnessId::Strata;

#[derive(Deserialize)]
struct State {
    #[serde(rename = "agentTools")]
    agent_tools: Option<AgentTools>,
    #[serde(rename = "skillPreferences")]
    skill_preferences: Option<BTreeMap<String, Value>>,
}

#[derive(Deserialize)]
struct AgentTools {
    custom: Option<Value>,
}

/// One custom tool server → its shape.
fn shape(tool: &Value) -> Option<mcp::Shape<'_>> {
    let address = tool.get("address")?.as_str()?.trim();
    if address.is_empty() {
        return None;
    }
    let is_url = address
        .get(..8)
        .is_some_and(|h| h.eq_ignore_ascii_case("https://"))
        || address
            .get(..7)
            .is_some_and(|h| h.eq_ignore_ascii_case("http://"));
    Some(if is_url {
        mcp::Shape {
            kind: Some("http"),
            url: Some(address),
            ..Default::default()
        }
    } else {
        mcp::Shape {
            kind: Some("stdio"),
            command: Some(mcp::Command::Program(address)),
            arg_count: Some(
                tool.get("args")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            ),
            ..Default::default()
        }
    })
}

impl Ctx<'_> {
    /// Reads `state.json` once: skill switches now, tool servers later.
    pub(super) fn load_strata_state(&mut self) -> Option<()> {
        let path = self.paths.strata_state();
        let state = self.read_json::<State>(H, &path, false)?;
        for (id, pref) in state.skill_preferences.unwrap_or_default() {
            if let Some(on) = pref.get("enabled").and_then(Value::as_bool) {
                self.strata_skill_prefs.insert(id, on);
            }
        }
        self.strata_tools = state.agent_tools.and_then(|t| t.custom);
        Some(())
    }

    pub(super) fn scan_strata_skills(&mut self) {
        if !self.detected(H) {
            return;
        }
        let own = [(H, Role::Own)];
        let p = self.paths;
        for dir in [p.dsh_skills(), p.strata_agent_home().join("skills")] {
            self.scan_dir(
                Kind::Skill,
                &dir,
                Layout::Skills,
                &own,
                H,
                &Extra::default(),
            );
        }
        self.scan_dir(
            Kind::Skill,
            &p.strata_skills(),
            Layout::Skills,
            &own,
            H,
            &Extra {
                strata_pref_prefix: Some("my-"),
                ..Extra::default()
            },
        );
    }

    /// Settings → Tools: the person's own tool servers.
    pub(super) fn scan_strata_mcp(&mut self) {
        let Some(custom) = self.strata_tools.take() else {
            return;
        };
        let path = self.paths.strata_state();
        let Some(list) = custom.as_array() else {
            let msg = unexpected_key(&self.display.path(&path), "agentTools.custom");
            self.error(H, msg);
            return;
        };
        for tool in list {
            if tool.get("kind").and_then(Value::as_str) != Some("server") {
                continue;
            }
            let Some(name) = tool
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty())
            else {
                let p = self.display.path(&path);
                let msg = text!(
                    "{p} に名前のないツールサーバーがあります",
                    "{p} has a tool server without a name",
                    p = p,
                );
                self.error(H, msg);
                continue;
            };
            let about = tool
                .get("about")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let enabled = Some(tool.get("enabled").and_then(Value::as_bool) != Some(false));
            self.push_mcp_shape(
                H,
                McpForm::Strata,
                name,
                shape(tool),
                about,
                Scope::User,
                None,
                &path,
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
    fn tool_server_shapes() {
        let none = |_: &str| false;
        let s = shape(&json!({"address": "https://h/mcp?token=SECRET", "args": []}))
            .unwrap()
            .summary("f", &none);
        assert_eq!(s.transport, crate::model::Transport::Http);
        assert_eq!(s.url.as_deref(), Some("https://h/mcp?…"));
        assert_eq!(s.arg_count, None);
        let s = shape(
            &json!({"address": "C:\\Tools\\SECRET dir\\srv.exe", "args": ["--key", "SECRET"]}),
        )
        .unwrap()
        .summary("f", &none);
        assert_eq!(s.transport, crate::model::Transport::Stdio);
        assert_eq!(s.command.as_deref(), Some("srv.exe"));
        assert_eq!(s.arg_count, Some(2));
        assert!(!serde_json::to_string(&s).unwrap().contains("SECRET"));
        assert!(shape(&json!({"address": "  "})).is_none());
        assert!(shape(&json!({})).is_none());
    }
}
