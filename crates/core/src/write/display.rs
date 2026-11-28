//! What the confirmation screen shows of a plan: per file, the keys that
//! change with their old and new values, masked.
//!
//! The lines are computed from the bytes that will be written (old and new
//! state parsed and compared), so the screen cannot drift from the plan.
//! Values are shown only where they are known to be harmless (switch
//! values, skill names, `enabled`, ...). Everything else follows the masking
//! rules of the listing: `env` / `headers` values and `args` hidden, URLs
//! without user info and query, commands reduced to the program's file name,
//! and any other string or number replaced by `••••`.

use serde::Serialize;
use serde_json::Value;

use super::engine::{Change, CliCommand, Effect, Format, Plan, PlanKind, Role, Skipped, Snap};
use crate::paths::Paths;
use crate::scan::mcp::{command_file_name, mask_url};
use crate::scan::util::Display;
use crate::text::Text;

/// Lines shown per file at most.
const MAX_LINES: usize = 60;
/// Characters of one rendered value at most.
const MAX_VALUE_CHARS: usize = 240;

pub const MASK: &str = "••••";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub path: String,
    /// `edit`, `create`, `delete`, `unlink` (a link is removed, its target
    /// stays) or `link` (a link is created).
    pub action: &'static str,
    pub role: Role,
    pub lines: Vec<DiffLine>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<Text>,
    /// The new state is what an external CLI is expected to write (acm
    /// writes nothing; the file is backed up and checked afterwards).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub predicted: bool,
}

/// `POST /api/plans` and `POST /api/backups/{id}/restore-plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub id: String,
    pub digest: String,
    pub kind: PlanKind,
    pub title: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    pub created_at: String,
    pub effects: Vec<Effect>,
    pub skipped: Vec<Skipped>,
    pub files: Vec<FileView>,
    /// Where the old states go when it is applied (`~` form).
    pub backup_dir: String,
    pub notes: Vec<Text>,
    /// External commands the plan runs, as they will be started.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CliCommand>,
    /// Some value in `files[].lines` is hidden ([`MASK`]).
    pub masked: bool,
}

/// How a string at a key path may be shown.
enum Show {
    Plain,
    Command,
    Url,
    Path,
    Mask,
}

const SECRET_PARTS: [&str; 8] = [
    "secret",
    "token",
    "password",
    "passwd",
    "apikey",
    "api_key",
    "credential",
    "bearer",
];

fn is_masked_area(k: &str) -> bool {
    matches!(
        k.to_ascii_lowercase().as_str(),
        "env" | "environment" | "headers" | "http_headers" | "env_http_headers" | "oauth" | "args"
    )
}

/// `path` is exactly `pattern` (`*` matches any one key).
fn at(path: &[String], pattern: &[&str]) -> bool {
    path.len() == pattern.len() && path.iter().zip(pattern).all(|(k, p)| *p == "*" || k == p)
}

/// `path` starts with `prefix` (`*` matches any one key).
fn under(path: &[String], prefix: &[&str]) -> bool {
    path.len() >= prefix.len() && at(&path[..prefix.len()], prefix)
}

/// Where MCP servers sit, by harness: `<root>.<server>.<field>`.
const SERVER_ROOTS: [&[&str]; 6] = [
    &["mcpServers"],
    &["projects", "*", "mcpServers"],
    &["mcp"],
    &["mcp", "servers"],
    &["mcp_servers"],
    &["servers"],
];

/// Lists of server names in Claude Code's files.
const NAME_LISTS: [&str; 4] = [
    "disabledMcpServers",
    "enabledMcpServers",
    "disabledMcpjsonServers",
    "enabledMcpjsonServers",
];

/// Rule for a string value at `path` (keys only; indices are skipped).
/// Values are shown only at known places in the document (a switch, a
/// server's `type`), never because a key happens to have a certain name:
/// a server called `ask` or `permission` is still masked.
fn rule(path: &[String]) -> Show {
    if path.iter().any(|k| is_masked_area(k))
        || path.iter().any(|k| {
            let l = k.to_ascii_lowercase();
            SECRET_PARTS.iter().any(|s| l.contains(s))
        })
    {
        return Show::Mask;
    }
    let last = path.last().map(String::as_str).unwrap_or("");
    for root in SERVER_ROOTS {
        if path.len() == root.len() + 2 && under(path, root) {
            return match last {
                "command" => Show::Command,
                "url" => Show::Url,
                "type" | "transport" => Show::Plain,
                _ => Show::Mask,
            };
        }
    }
    let plain = at(path, &["skillOverrides", "*"])
        || at(path, &["disabledSkills"])
        || NAME_LISTS
            .iter()
            .any(|l| at(path, &[*l]) || at(path, &["projects", "*", *l]))
        || ["deny", "allow", "ask"]
            .iter()
            .any(|l| at(path, &["permissions", *l]))
        || ["action", "resource", "effect"]
            .iter()
            .any(|l| at(path, &["permissions", *l]))
        || under(path, &["permission"])
        || at(path, &["enabledPlugins", "*"])
        || ["agent", "mode", "agents"]
            .iter()
            .any(|m| at(path, &[*m, "*", "disable"]) || at(path, &[*m, "*", "disabled"]))
        || at(path, &["skills", "config", "name"])
        || at(path, &["skills", "config", "enabled"])
        || at(path, &["plugins", "*", "enabled"]);
    if plain {
        return Show::Plain;
    }
    if at(path, &["skills", "config", "path"]) {
        return Show::Path;
    }
    Show::Mask
}

fn clip(s: String) -> String {
    if s.chars().count() <= MAX_VALUE_CHARS {
        return s;
    }
    let mut t: String = s.chars().take(MAX_VALUE_CHARS).collect();
    t.push('…');
    t
}

/// Renders `v` (found at `path`) with the masking rules.
fn render(path: &[String], v: &Value, home: &Display) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(_) => match rule(path) {
            Show::Plain => v.to_string(),
            _ => MASK.into(),
        },
        Value::String(s) => match rule(path) {
            Show::Plain => serde_json::to_string(s).unwrap_or_default(),
            Show::Command => format!(
                "\"{}\"",
                command_file_name(s).unwrap_or_else(|| MASK.to_string())
            ),
            Show::Url => format!("\"{}\"", mask_url(s)),
            Show::Path => format!("\"{}\"", home.path(std::path::Path::new(s))),
            Show::Mask => format!("\"{MASK}\""),
        },
        Value::Array(a) => {
            let last = path.last().map(String::as_str).unwrap_or("");
            let parts: Vec<String> = a
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    // `command = ["prog", "arg", ...]` (OpenCode): the
                    // program's name and the arguments hidden.
                    if last == "command" && i > 0 {
                        return format!("\"{MASK}\"");
                    }
                    render(path, x, home)
                })
                .collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, x)| {
                    let mut p = path.to_vec();
                    p.push(k.clone());
                    format!(
                        "{}: {}",
                        serde_json::to_string(k).unwrap_or_default(),
                        render(&p, x, home)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn key_label(path: &[String]) -> String {
    let mut s = String::new();
    for k in path {
        if k == "[]" {
            s.push_str("[]");
            continue;
        }
        if !s.is_empty() {
            s.push('.');
        }
        let simple = !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        if simple {
            s.push_str(k);
        } else {
            s.push_str(&serde_json::to_string(k).unwrap_or_default());
        }
    }
    s
}

fn diff(
    path: &mut Vec<String>,
    a: Option<&Value>,
    b: Option<&Value>,
    home: &Display,
    out: &mut Vec<DiffLine>,
) {
    if a == b {
        return;
    }
    match (a, b) {
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            for (k, vb) in y {
                path.push(k.clone());
                diff(path, x.get(k), Some(vb), home, out);
                path.pop();
            }
            for (k, va) in x {
                if !y.contains_key(k) {
                    path.push(k.clone());
                    diff(path, Some(va), None, home, out);
                    path.pop();
                }
            }
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) => {
            // Items added and removed (switch lists, rule arrays).
            let label = key_label(path);
            path.push("[]".into());
            let rule_path: Vec<String> = path[..path.len() - 1].to_vec();
            for v in x.iter().filter(|v| !y.contains(v)) {
                out.push(DiffLine {
                    key: format!("{label}[]"),
                    before: Some(clip(render(&rule_path, v, home))),
                    after: None,
                });
            }
            for v in y.iter().filter(|v| !x.contains(v)) {
                out.push(DiffLine {
                    key: format!("{label}[]"),
                    before: None,
                    after: Some(clip(render(&rule_path, v, home))),
                });
            }
            path.pop();
        }
        // A top-level container that appears or disappears as a whole
        // (`skillOverrides`, `permissions`, `skills` created for one switch),
        // or a flat map: one line per key, like an edit inside it. Deeper
        // entries (an MCP server) stay one line.
        (Some(Value::Object(m)), None) | (None, Some(Value::Object(m)))
            if !m.is_empty()
                && (path.len() < 2 || m.values().all(|v| !v.is_object() && !v.is_array())) =>
        {
            let gone = a.is_some();
            for (k, v) in m {
                path.push(k.clone());
                if gone {
                    diff(path, Some(v), None, home, out);
                } else {
                    diff(path, None, Some(v), home, out);
                }
                path.pop();
            }
        }
        // A list that appears or disappears: its items, as added or removed.
        (Some(Value::Array(_)), None) | (None, Some(Value::Array(_))) => {
            let empty = Value::Array(Vec::new());
            diff(path, a.or(Some(&empty)), b.or(Some(&empty)), home, out);
        }
        _ => out.push(DiffLine {
            key: key_label(path),
            before: a.map(|v| clip(render(path, v, home))),
            after: b.map(|v| clip(render(path, v, home))),
        }),
    }
}

fn parse(format: Format, s: &Snap) -> Option<Option<Value>> {
    match s {
        Snap::Absent => Some(None),
        Snap::Link { .. } => None,
        Snap::File(b) => {
            let v = match format {
                Format::Json => std::str::from_utf8(b)
                    .ok()
                    .and_then(|t| crate::scan::jsonc::parse(t.trim_start_matches('\u{feff}')).ok()),
                Format::Toml => crate::scan::parse_toml(b),
                Format::Raw => None,
            }?;
            Some(Some(v))
        }
    }
}

fn action(c: &Change) -> &'static str {
    match (&c.before, &c.after) {
        (Snap::Link { .. }, Snap::Absent) => "unlink",
        (_, Snap::Link { .. }) => "link",
        (Snap::Absent, _) => "create",
        (_, Snap::Absent) => "delete",
        _ => "edit",
    }
}

fn file_view(c: &Change, home: &Display) -> FileView {
    let mut lines = Vec::new();
    let mut summary = c.summary.clone();
    let structured = c.role == Role::Config && c.format != Format::Raw;
    if structured {
        match (parse(c.format, &c.before), parse(c.format, &c.after)) {
            (Some(a), Some(b)) => diff(&mut Vec::new(), a.as_ref(), b.as_ref(), home, &mut lines),
            _ => {
                summary.get_or_insert_with(|| {
                    crate::text!(
                        "内容を読めないため、差分は出せません",
                        "acm cannot read the contents, so it shows no diff"
                    )
                });
            }
        }
    }
    if summary.is_none() && lines.is_empty() {
        summary = Some(match (&c.before, &c.after) {
            (Snap::Link { target, .. }, Snap::Absent) => crate::text!(
                "リンクだけを外します(リンク先 {target} はそのまま)",
                "Removes the link only (what it points to, {target}, stays as it is)",
                target = home.path(target),
            ),
            (_, Snap::Link { target, .. }) => crate::text!(
                "リンクを作ります(リンク先 {target})",
                "Creates a link (to {target})",
                target = home.path(target),
            ),
            (_, Snap::File(b)) if b.len() == 1 => crate::text!(
                "{n} バイトのファイルにします",
                "Writes a file of {n} byte",
                n = b.len(),
            ),
            (_, Snap::File(b)) => crate::text!(
                "{n} バイトのファイルにします",
                "Writes a file of {n} bytes",
                n = b.len(),
            ),
            (Snap::File(b), Snap::Absent) if b.len() == 1 => crate::text!(
                "{n} バイトのファイルを消します",
                "Deletes a file of {n} byte",
                n = b.len(),
            ),
            (Snap::File(b), Snap::Absent) => crate::text!(
                "{n} バイトのファイルを消します",
                "Deletes a file of {n} bytes",
                n = b.len(),
            ),
            _ => Text::default(),
        });
    }
    let truncated = lines.len() > MAX_LINES;
    lines.truncate(MAX_LINES);
    FileView {
        path: home.path(&c.path),
        action: action(c),
        role: c.role,
        lines,
        truncated,
        summary: summary.filter(|s| !s.is_empty()),
        warning: c.warning.clone(),
        predicted: false,
    }
}

/// The screen's view of `plan`.
pub fn view(paths: &Paths, plan: &Plan) -> PlanView {
    let home = Display::new(paths.home());
    let files: Vec<FileView> = plan
        .changes
        .iter()
        .map(|c| {
            let mut f = file_view(c, &home);
            f.predicted = !plan.commands.is_empty() && c.role == Role::Config;
            f
        })
        .collect();
    let masked = files.iter().flat_map(|f| &f.lines).any(|l| {
        [&l.before, &l.after]
            .into_iter()
            .flatten()
            .any(|v| v.contains(MASK))
    });
    PlanView {
        id: plan.id.clone(),
        digest: plan.digest.clone(),
        kind: plan.kind,
        title: plan.title.clone(),
        asset_id: plan.asset_id.clone(),
        enabled: plan.enabled,
        created_at: plan.created_at.clone(),
        effects: plan.effects.clone(),
        skipped: plan.skipped.clone(),
        files,
        backup_dir: home.path(&paths.backups_dir().join(&plan.backup_id)),
        notes: plan.notes.clone(),
        commands: plan.commands.clone(),
        masked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(a: Value, b: Value) -> Vec<DiffLine> {
        let mut out = Vec::new();
        diff(
            &mut Vec::new(),
            Some(&a),
            Some(&b),
            &Display::new(std::path::Path::new("h")),
            &mut out,
        );
        out
    }

    /// `masked` says whether a value on the screen is hidden.
    #[test]
    fn masked_says_whether_a_value_is_hidden() {
        use super::super::engine::{Change, Plan};
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let plan = |before: Value, after: Value| {
            let change = Change {
                path: paths.claude_settings(),
                before: Snap::File(serde_json::to_vec(&before).unwrap()),
                after: Snap::File(serde_json::to_vec(&after).unwrap()),
                format: Format::Json,
                role: Role::Config,
                summary: None,
                warning: None,
            };
            Plan::new(
                PlanKind::Toggle,
                crate::text!("題", "Title"),
                None,
                Some(false),
                vec![change],
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        };
        let v = view(
            &paths,
            &plan(json!({}), json!({"skillOverrides": {"pdf": "off"}})),
        );
        assert!(!v.masked);
        assert_eq!(v.title.en(), "Title");
        let v = view(
            &paths,
            &plan(
                json!({"mcpServers": {"s": {"command": "node", "env": {"K": "SECRET"}}}}),
                json!({"mcpServers": {}}),
            ),
        );
        assert!(v.masked, "{:?}", v.files);
        let j = serde_json::to_value(&v).unwrap();
        assert_eq!(j["masked"], true);
        assert_eq!(j["title"], json!({"ja": "題", "en": "Title"}));
    }

    /// Values are shown by their place in the document, not by key names:
    /// servers called `ask`, `permission` or `skillOverrides` stay masked.
    #[test]
    fn server_names_do_not_unmask_values() {
        for name in [
            "ask",
            "allow",
            "deny",
            "permission",
            "skillOverrides",
            "disabledSkills",
            "name",
        ] {
            for root in [json!({"mcpServers": {}}), json!({"mcp": {}})] {
                let key = if root.get("mcp").is_some() {
                    "mcp"
                } else {
                    "mcpServers"
                };
                let mut after = root.clone();
                after[key][name] = json!({"command": "node", "cwd": "C:/SECRET/dir", "type": "local", "note": "SECRET-note"});
                let l = lines(root.clone(), after);
                let text = format!("{l:?}");
                assert!(!text.contains("SECRET"), "{name} under {key}: {text}");
                assert!(text.contains("node") && text.contains("local"), "{text}");
            }
        }
        // A switch is still shown at its place.
        let l = lines(
            json!({"permission": {"skill": {}}}),
            json!({"permission": {"skill": {"pdf": "deny"}}}),
        );
        assert_eq!(l[0].after.as_deref(), Some("\"deny\""));
    }

    #[test]
    fn switches_are_shown_values_are_masked() {
        let l = lines(
            json!({"skillOverrides": {}}),
            json!({"skillOverrides": {"pdf": "off"}}),
        );
        assert_eq!(l[0].key, "skillOverrides.pdf");
        assert_eq!(l[0].after.as_deref(), Some("\"off\""));
        let l = lines(
            json!({"mcpServers": {"s": {"command": "C:\\secret-dir\\x.exe --token SECRET", "args": ["SECRET"], "env": {"K": "SECRET"}, "url": "https://u:SECRET@h/p?k=SECRET"}}}),
            json!({"mcpServers": {}}),
        );
        let text = format!("{l:?}");
        assert!(
            !text.contains("SECRET") && !text.contains("secret-dir"),
            "{text}"
        );
        assert!(
            text.contains("x.exe") && text.contains("https://h/p?…"),
            "{text}"
        );
        let l = lines(
            json!({"disabledSkills": ["a"]}),
            json!({"disabledSkills": ["a", "b"]}),
        );
        assert_eq!(
            l,
            vec![DiffLine {
                key: "disabledSkills[]".into(),
                before: None,
                after: Some("\"b\"".into())
            }]
        );
        // Unknown strings and numbers are masked; booleans are not.
        let l = lines(json!({"userID": "x", "n": 1, "e": true}), json!({}));
        assert!(l.iter().all(|d| d.before.as_deref() != Some("\"x\"")));
        assert!(l.iter().any(|d| d.before.as_deref() == Some("true")));
        let l = lines(
            json!({"m": {"cmd": {"command": ["npx", "-y", "SECRET"]}}}),
            json!({}),
        );
        assert!(!format!("{l:?}").contains("SECRET"));
    }
}
