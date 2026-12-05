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
//!
//! An update plan (P5) gets its own part, [`UpdatePlanView`]: the files of
//! the skill folder it rewrites are counted and listed there (by their
//! path in the folder), and `files` keeps the other files (the lock file).
//! In the lock file, the three values an update writes for each skill are
//! shown, whatever the skill is called. A git update writes no file
//! itself: the files its fast-forward changes are listed the same way,
//! from the toplevel of the working tree, and `git` names the settings
//! and hooks of the repository. An update by an official CLI writes no
//! file of acm's either: `plugin` says what the CLI is expected to rewrite,
//! what the new version may bring and (Copilot) the copies it may clear.
//!
//! A marketplace's plan (stage M) has [`MarketPlanView`]: acm writes no
//! file of its own, so the writes and the plugins it lists are all what the
//! CLI is expected to do. Every Copilot plan gets the warning about the
//! copies its CLI may clear, and Copilot's and Codex's the one about their
//! app running.

use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::engine::{
    Change, CliCommand, Effect, Expect, Format, Plan, PlanKind, Role, Skipped, Snap,
};
use crate::market::manage::{
    MarketAction, MarketPlanInfo, MarketRole, PluginsFate, WriteChange, words as market_words,
};
use crate::market::model::MarketSourceKind;
use crate::model::{HarnessId, Scope, UpdateMethod};
use crate::paths::Paths;
use crate::scan::mcp::{command_file_name, mask_url, mask_urls_in};
use crate::scan::util::{Display, mask_user_dirs};
use crate::text::Text;
use crate::update::plugins::{PluginBrings, PluginPlanInfo};
use crate::update::{
    Commits, FolderInfo, GitPlanInfo, NetworkUse, UndoScope, UpdatePlanInfo, names,
};

/// Lines shown per file at most.
const MAX_LINES: usize = 60;
/// Characters of one rendered value at most.
const MAX_VALUE_CHARS: usize = 240;
/// Files of an update's folder listed at most (each list); the rest is
/// counted.
pub const MAX_FOLDER_PATHS: usize = 100;
/// Characters of one path in an update's folder at most.
const MAX_FOLDER_PATH_CHARS: usize = 260;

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
    pub commands: Vec<CommandView>,
    /// Some value in `files[].lines` is hidden ([`MASK`]).
    pub masked: bool,
    /// What an update plan is about (P5; `kind` is `update`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdatePlanView>,
    /// What a marketplace's plan is about (stage M; `kind` is `market`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market: Option<MarketPlanView>,
}

/// One of `PlanView.commands` (`CliCommand` in `ui/src/lib/types.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandView {
    #[serde(flatten)]
    pub command: CliCommand,
    /// `check`: a command of a marketplace's plan that only checks (stage
    /// M); absent for the operation itself and for every other plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
}

fn command_view(c: &CliCommand, paths: &Paths, home: &Display) -> CommandView {
    CommandView {
        role: match &c.expect {
            Expect::Market(m) if m.role == MarketRole::Check => Some("check"),
            _ => None,
        },
        command: CliCommand {
            args: c.args.iter().map(|a| shown_arg(paths, home, a)).collect(),
            ..c.clone()
        },
    }
}

/// Other projects named at most.
const MAX_OTHER_PROJECTS: usize = 5;

/// `PlanView.market` (`MarketPlanView` in `ui/src/lib/types.ts`). Paths are
/// in the `~` form with user folder names hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketPlanView {
    pub harness: HarnessId,
    pub action: MarketAction,
    /// Absent when it is not known before the run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Copilot's `--force`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<MarketSourceView>,
    /// What the CLI is expected to rewrite.
    pub writes: Vec<MarketWriteView>,
    /// The plugins a removal takes along, or leaves (`plugins_fate`).
    /// At most [`MAX_FOLDER_PATHS`]; the others are counted in
    /// `plugins_more`.
    pub plugins: Vec<MarketPluginView>,
    #[serde(skip_serializing_if = "is_zero")]
    pub plugins_more: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugins_fate: Option<PluginsFate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_projects: Option<MarketOtherProjectsView>,
    /// What the CLI may connect to (outside acm's allow list).
    pub network: Vec<MarketNetworkView>,
    pub cautions: Vec<Text>,
    /// Copilot: the copies of plugins from directory marketplaces its CLI
    /// may clear.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleanup: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub cleanup_more: u32,
    /// Copilot: the `enabledPlugins` entries of those plugins its CLI may
    /// take out of `cleanup_settings` (`name@marketplace`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleanup_entries: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub cleanup_entries_more: u32,
    /// The settings file of `cleanup_entries` (absent without any).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup_settings: Option<String>,
    /// A removal acm cannot offer to reverse, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_readd: Option<Text>,
    /// The files copied before the run for the record only
    /// ([`Plan::kept`]; acm restores nothing from them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
    /// The settings files whose comments the CLI's rewrite loses.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments_lost: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketSourceView {
    pub kind: MarketSourceKind,
    pub shown: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// Which form acm took it for.
    pub read: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketWriteView {
    pub path: String,
    pub what: Text,
    pub change: WriteChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketPluginView {
    /// `name@marketplace`.
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketOtherProjectsView {
    pub count: u32,
    /// The first [`MAX_OTHER_PROJECTS`].
    pub shown: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketNetworkView {
    pub host: String,
    pub what: Text,
    /// The program that connects.
    pub by: String,
}

/// `PlanView.update` (`UpdatePlanView` in `ui/src/lib/types.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlanView {
    pub method: UpdateMethod,
    /// The installed version and the new one (7-digit hashes or versions).
    pub from: String,
    pub to: String,
    /// `owner/repo`, a host, `name@marketplace`.
    pub origin: String,
    pub readers: Vec<HarnessId>,
    /// The new version is used after the harness starts again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
    pub undo: UndoScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commits: Option<Commits>,
    pub network: Vec<NetworkUse>,
    pub cautions: Vec<Text>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub affected_assets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_files: Option<u32>,
    /// A git fast-forward (P5c): the working tree and what in it starts
    /// programs. Its files are listed in `folder` (rooted at the toplevel).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<GitPlanView>,
    /// An update by an official CLI (P5d).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginPlanView>,
}

/// `UpdatePlanView.plugin`: what an official CLI's update is expected to
/// rewrite (acm writes none of it: the screen calls it predicted), what the
/// new version may bring (`brings.known` is false when acm cannot tell in
/// advance) and, for Copilot, the copies of plugins from directory
/// marketplaces its CLI may clear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPlanView {
    pub harness: HarnessId,
    /// `name@marketplace`
    pub key: String,
    pub predicted: Vec<Text>,
    pub brings: PluginBrings,
    /// The local copy of the marketplace has the installed version (it may
    /// be out of date): acm does not know the new version, nor what it
    /// brings (`brings.known` is false).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub copy_same: bool,
    /// The settings file of the CLI (`~` form): the one whose
    /// `enabledPlugins` holds `cleanup_entries`.
    pub settings: String,
    /// Copilot: the directory marketplaces of its settings (their plugins'
    /// copies and entries are what it may clear). Empty for Claude Code.
    pub cleanup_markets: Vec<String>,
    /// `~` form, at most [`MAX_FOLDER_PATHS`].
    pub cleanup: Vec<String>,
    /// Copies besides those in `cleanup`.
    #[serde(skip_serializing_if = "is_zero")]
    pub cleanup_more: u32,
    /// Copilot: the `enabledPlugins` entries of those marketplaces' plugins
    /// it may take out (`name@marketplace`), at most [`MAX_FOLDER_PATHS`].
    pub cleanup_entries: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub cleanup_entries_more: u32,
}

/// `UpdatePlanView.git`: the working tree a fast-forward rewrites, the
/// settings git follows that start programs (names and scopes, never
/// values) and the hooks it has (acm does not run them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPlanView {
    /// The toplevel (`~` form, other user folders masked).
    pub toplevel: String,
    pub branch: String,
    pub remote: String,
    /// The remote's host only (none for a remote on this PC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub config: Vec<crate::update::git::ConfigName>,
    pub hooks: Vec<String>,
}

/// The skill folder an update rewrites, as the screen lists it (for a git
/// update, the working tree). Paths are relative to the folder, with `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    /// The folder (`~` form).
    pub root: String,
    pub added: u32,
    pub modified: u32,
    pub removed: u32,
    /// The files that change, in the order they are written (at most
    /// [`MAX_FOLDER_PATHS`]).
    pub paths: Vec<FolderPath>,
    /// Files that change besides those in `paths`.
    pub more: u32,
    /// Files left as they are (at most [`MAX_FOLDER_PATHS`]).
    pub kept: Vec<String>,
    /// Files left as they are besides those in `kept`.
    #[serde(skip_serializing_if = "is_zero")]
    pub kept_more: u32,
    /// Files the person changed that the update overwrites (all of them).
    pub overwritten_local: Vec<String>,
    /// Files that can run that the update adds or changes (all of them).
    pub executables: Vec<String>,
}

/// One file of [`FolderView::paths`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderPath {
    pub path: String,
    /// `create`, `edit` or `delete`.
    pub action: &'static str,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Which document a file is, for the rules of what may be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doc {
    /// A harness's settings: the rules of [`rule`].
    Settings,
    /// The skills tool's lock file: besides the masking, the values an
    /// update writes for each skill ([`lock_rule`]).
    SkillLock,
}

/// What [`diff`] and [`render`] need besides the values.
struct Ctx<'a> {
    home: &'a Display,
    doc: Doc,
}

/// How a string at a key path may be shown.
enum Show {
    Plain,
    Command,
    Url,
    Path,
    /// Shown when it looks like a git object id (40 or 64 hex digits).
    Hash,
    /// Shown when it looks like an ISO 8601 time.
    Time,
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

/// The values an update writes to the lock file (`skills.<name>.…`). They
/// come before the masking by key names, so a skill called `my-token` or
/// `env` still shows them; each is shown only when it looks like what it
/// is ([`Show::Hash`], [`Show::Time`]). Every other value of the lock file
/// stays masked.
fn lock_rule(path: &[String]) -> Option<Show> {
    if path.len() != 3 || path[0] != "skills" {
        return None;
    }
    match path[2].as_str() {
        "skillFolderHash" | "commit" => Some(Show::Hash),
        "updatedAt" => Some(Show::Time),
        _ => None,
    }
}

/// 40 or 64 hex digits (a SHA-1 or SHA-256 object id).
fn is_hash(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `YYYY-MM-DDTHH:MM:SS`, then fractions and a zone (`Z`, `+09:00`).
fn is_time(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    (20..=35).contains(&b.len())
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && b[19..]
            .iter()
            .all(|c| c.is_ascii_digit() || b".:+-Z".contains(c))
}

/// Rule for a string value at `path` (keys only; indices are skipped) in
/// a document. Values are shown only at known places in the document (a
/// switch, a server's `type`), never because a key happens to have a
/// certain name: a server called `ask` or `permission` is still masked.
fn rule(path: &[String], doc: Doc) -> Show {
    if doc == Doc::SkillLock
        && let Some(s) = lock_rule(path)
    {
        return s;
    }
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
fn render(path: &[String], v: &Value, ctx: &Ctx) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(_) => match rule(path, ctx.doc) {
            Show::Plain => v.to_string(),
            _ => MASK.into(),
        },
        Value::String(s) => match rule(path, ctx.doc) {
            Show::Plain => serde_json::to_string(s).unwrap_or_default(),
            Show::Hash if is_hash(s) => serde_json::to_string(s).unwrap_or_default(),
            Show::Time if is_time(s) => serde_json::to_string(s).unwrap_or_default(),
            Show::Command => format!(
                "\"{}\"",
                command_file_name(s).unwrap_or_else(|| MASK.to_string())
            ),
            Show::Url => format!("\"{}\"", mask_url(s)),
            Show::Path => format!("\"{}\"", ctx.home.path(Path::new(s))),
            Show::Hash | Show::Time | Show::Mask => format!("\"{MASK}\""),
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
                    render(path, x, ctx)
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
                        render(&p, x, ctx)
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
    ctx: &Ctx,
    out: &mut Vec<DiffLine>,
) {
    if a == b {
        return;
    }
    match (a, b) {
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            for (k, vb) in y {
                path.push(k.clone());
                diff(path, x.get(k), Some(vb), ctx, out);
                path.pop();
            }
            for (k, va) in x {
                if !y.contains_key(k) {
                    path.push(k.clone());
                    diff(path, Some(va), None, ctx, out);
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
                    before: Some(clip(render(&rule_path, v, ctx))),
                    after: None,
                });
            }
            for v in y.iter().filter(|v| !x.contains(v)) {
                out.push(DiffLine {
                    key: format!("{label}[]"),
                    before: None,
                    after: Some(clip(render(&rule_path, v, ctx))),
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
                    diff(path, Some(v), None, ctx, out);
                } else {
                    diff(path, None, Some(v), ctx, out);
                }
                path.pop();
            }
        }
        // A list that appears or disappears: its items, as added or removed.
        (Some(Value::Array(_)), None) | (None, Some(Value::Array(_))) => {
            let empty = Value::Array(Vec::new());
            diff(path, a.or(Some(&empty)), b.or(Some(&empty)), ctx, out);
        }
        _ => out.push(DiffLine {
            key: key_label(path),
            before: a.map(|v| clip(render(path, v, ctx))),
            after: b.map(|v| clip(render(path, v, ctx))),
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

fn file_view(c: &Change, home: &Display, doc: Doc) -> FileView {
    let mut lines = Vec::new();
    let mut summary = c.summary.clone();
    let structured = c.role == Role::Config && c.format != Format::Raw;
    if structured {
        match (parse(c.format, &c.before), parse(c.format, &c.after)) {
            (Some(a), Some(b)) => diff(
                &mut Vec::new(),
                a.as_ref(),
                b.as_ref(),
                &Ctx { home, doc },
                &mut lines,
            ),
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

/// `p` relative to `root` (which holds it), with `/`, in the case it is
/// written; cut to one line (the names come from a source).
fn relative(root: &Path, p: &Path) -> String {
    let rel: Vec<String> = match p.strip_prefix(root) {
        Ok(r) => r
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect(),
        // The same folder written another way (case, `\\?\`): as many
        // parts as `p` has below it.
        Err(_) => {
            let below = names::parts(p)
                .len()
                .saturating_sub(names::parts(root).len());
            let own: Vec<String> = p
                .components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect();
            own[own.len().saturating_sub(below)..].to_vec()
        }
    };
    crate::market::text::line(&rel.join("/"), MAX_FOLDER_PATH_CHARS)
}

/// Names from a source, cut to one line each.
fn clean(names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|n| crate::market::text::line(n, MAX_FOLDER_PATH_CHARS))
        .collect()
}

/// At most [`MAX_FOLDER_PATHS`] names, cut to one line each, and how many
/// were left out.
fn capped(names: &[String]) -> (Vec<String>, u32) {
    let shown = clean(&names[..names.len().min(MAX_FOLDER_PATHS)]);
    (shown, count(names.len().saturating_sub(MAX_FOLDER_PATHS)))
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The file `c` is one of the skill folder's (listed in the folder, not
/// in `files`).
fn in_folder(f: &FolderInfo, c: &Change) -> bool {
    c.role == Role::File && names::inside(&f.root, &c.path)
}

fn folder_view(f: &FolderInfo, changes: &[Change], home: &Display) -> FolderView {
    let (mut added, mut modified, mut removed) = (0usize, 0usize, 0usize);
    let mut paths: Vec<FolderPath> = Vec::new();
    for c in changes.iter().filter(|c| in_folder(f, c)) {
        let action = match (&c.before, &c.after) {
            (Snap::Absent, _) => {
                added += 1;
                "create"
            }
            (_, Snap::Absent) => {
                removed += 1;
                "delete"
            }
            _ => {
                modified += 1;
                "edit"
            }
        };
        if paths.len() < MAX_FOLDER_PATHS {
            paths.push(FolderPath {
                path: relative(&f.root, &c.path),
                action,
            });
        }
    }
    let changed = added + modified + removed;
    let (kept, kept_more) = capped(&f.kept);
    FolderView {
        root: home.path(&f.root),
        added: count(added),
        modified: count(modified),
        removed: count(removed),
        more: count(changed - paths.len()),
        paths,
        kept,
        kept_more,
        // Warnings, and never more than the files that change: all of them.
        overwritten_local: clean(&f.overwritten_local),
        executables: clean(&f.executables),
    }
}

/// The working tree of a git update as the screen's folder: git writes
/// its files, so they come from the plan's diff, not from its changes.
fn git_folder_view(g: &GitPlanInfo, home: &Display) -> FolderView {
    let paths: Vec<FolderPath> = g
        .files
        .iter()
        .take(MAX_FOLDER_PATHS)
        .map(|(p, action)| FolderPath {
            path: crate::market::text::line(p, MAX_FOLDER_PATH_CHARS),
            action,
        })
        .collect();
    let changed = g.added.saturating_add(g.modified).saturating_add(g.removed);
    FolderView {
        root: mask_user_dirs(&home.path(&g.toplevel)),
        added: g.added,
        modified: g.modified,
        removed: g.removed,
        more: changed.saturating_sub(count(paths.len())),
        paths,
        kept: Vec::new(),
        kept_more: 0,
        overwritten_local: Vec::new(),
        executables: clean(&g.executables[..g.executables.len().min(MAX_FOLDER_PATHS)]),
    }
}

fn git_view(g: &GitPlanInfo, home: &Display) -> GitPlanView {
    GitPlanView {
        toplevel: mask_user_dirs(&home.path(&g.toplevel)),
        branch: crate::market::text::line(&g.branch, MAX_FOLDER_PATH_CHARS),
        remote: crate::market::text::line(&g.remote, MAX_FOLDER_PATH_CHARS),
        host: g.host.clone(),
        config: g.config.clone(),
        hooks: clean(&g.hooks),
    }
}

/// The screen's part of an update plan.
fn update_view(u: &UpdatePlanInfo, changes: &[Change], home: &Display) -> UpdatePlanView {
    let folder = match (&u.folder, &u.git) {
        (Some(f), _) => Some(folder_view(f, changes, home)),
        (None, Some(g)) => Some(git_folder_view(g, home)),
        (None, None) => None,
    };
    UpdatePlanView {
        method: u.method,
        from: u.from.clone(),
        to: u.to.clone(),
        origin: u.origin.clone(),
        readers: u.readers.clone(),
        restart: u.restart,
        undo: u.undo,
        folder,
        commits: u.commits.clone(),
        network: u.network.clone(),
        cautions: u.cautions.clone(),
        affected_assets: u.affected_assets.clone(),
        other_files: u.other_files,
        git: u.git.as_ref().map(|g| git_view(g, home)),
        plugin: u.plugin.as_ref().map(plugin_view),
    }
}

fn plugin_view(p: &PluginPlanInfo) -> PluginPlanView {
    let (cleanup, cleanup_more) = capped(&p.cleanup);
    let (cleanup_entries, cleanup_entries_more) = capped(&p.cleanup_entries);
    PluginPlanView {
        harness: p.harness,
        key: crate::market::text::line(&p.key, MAX_FOLDER_PATH_CHARS),
        predicted: p.predicted.clone(),
        brings: p.brings.clone(),
        copy_same: p.copy_same,
        settings: crate::market::text::line(&p.settings, MAX_FOLDER_PATH_CHARS),
        cleanup_markets: capped(&p.cleanup_markets).0,
        cleanup,
        cleanup_more,
        cleanup_entries,
        cleanup_entries_more,
    }
}

/// The cautions of a marketplace's plan, each once. What the screen says
/// from the view's other fields (the copies Copilot may clear, the comments
/// that are lost, closing the app) is not among them.
fn market_cautions(m: &MarketPlanInfo) -> Vec<Text> {
    let mut out: Vec<Text> = Vec::with_capacity(m.cautions.len());
    for c in &m.cautions {
        if !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

fn market_view(
    m: &MarketPlanInfo,
    kept: &[PathBuf],
    copilot_settings: PathBuf,
    home: &Display,
) -> MarketPlanView {
    let path = |p: &PathBuf| {
        crate::market::text::line(&mask_user_dirs(&home.path(p)), MAX_FOLDER_PATH_CHARS)
    };
    let one = |s: &str| crate::market::text::line(s, MAX_FOLDER_PATH_CHARS);
    // Masked by whoever made it; masked again here, where it leaves.
    let masked = |s: &str| one(&mask_user_dirs(&mask_urls_in(s)));
    MarketPlanView {
        harness: m.harness,
        action: m.action,
        name: m.name.as_deref().map(one),
        force: m.force,
        source: m.source.as_ref().map(|s| MarketSourceView {
            kind: s.kind,
            shown: masked(&s.shown),
            git_ref: s.git_ref.as_deref().map(one),
            read: m
                .source_read
                .clone()
                .unwrap_or_else(|| market_words::plan::source_read(s.kind)),
        }),
        writes: m
            .writes
            .iter()
            .map(|w| MarketWriteView {
                path: path(&w.path),
                what: w.what.clone(),
                change: w.change,
            })
            .collect(),
        plugins: m
            .plugins
            .iter()
            .take(MAX_FOLDER_PATHS)
            .map(|d| MarketPluginView {
                key: one(&d.key),
                scope: d.scope,
                project: d.project.as_ref().map(path),
                enabled: d.enabled,
                installed: d.installed,
            })
            .collect(),
        plugins_more: count(m.plugins.len().saturating_sub(MAX_FOLDER_PATHS)),
        plugins_fate: m.plugins_fate,
        other_projects: m.other_projects.as_ref().map(|o| MarketOtherProjectsView {
            count: o.count,
            shown: o.shown.iter().take(MAX_OTHER_PROJECTS).map(path).collect(),
        }),
        network: m
            .network
            .iter()
            .map(|n| MarketNetworkView {
                host: masked(&n.host),
                what: n.what.clone(),
                by: one(&n.by),
            })
            .collect(),
        cautions: market_cautions(m),
        cleanup: m.cleanup.iter().take(MAX_FOLDER_PATHS).map(path).collect(),
        cleanup_more: count(m.cleanup.len().saturating_sub(MAX_FOLDER_PATHS)),
        cleanup_entries: m
            .cleanup_entries
            .iter()
            .take(MAX_FOLDER_PATHS)
            .map(|k| one(k))
            .collect(),
        cleanup_entries_more: count(m.cleanup_entries.len().saturating_sub(MAX_FOLDER_PATHS)),
        cleanup_settings: (!m.cleanup_entries.is_empty()).then(|| path(&copilot_settings)),
        no_readd: m.no_readd.clone(),
        kept: kept.iter().map(path).collect(),
        comments_lost: m.comments_lost.iter().map(path).collect(),
    }
}

/// An argument of a command for the screen: git's folder of hooks in the
/// `~` form (as the folder the command starts in), the home as `~` and
/// user folder names hidden in any other.
fn shown_arg(paths: &Paths, home: &Display, a: &str) -> String {
    match a.strip_prefix("core.hooksPath=") {
        Some(dir) => format!(
            "core.hooksPath={}",
            crate::scan::util::mask_user_dirs(&home.path(Path::new(dir)))
        ),
        None => crate::write::engine::home_shown(paths, a),
    }
}

/// The screen's view of `plan`.
pub fn view(paths: &Paths, plan: &Plan) -> PlanView {
    let home = Display::new(paths.home());
    let locks = paths.skill_lock_locations();
    let doc_of = |p: &Path| {
        if locks.iter().any(|l| names::same(l, p)) {
            Doc::SkillLock
        } else {
            Doc::Settings
        }
    };
    let folder = plan.update.as_ref().and_then(|u| u.folder.as_ref());
    let files: Vec<FileView> = plan
        .changes
        .iter()
        .filter(|c| !folder.is_some_and(|f| in_folder(f, c)))
        .map(|c| {
            let mut f = file_view(c, &home, doc_of(&c.path));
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
        commands: plan
            .commands
            .iter()
            .map(|c| command_view(c, paths, &home))
            .collect(),
        masked,
        update: plan
            .update
            .as_ref()
            .map(|u| update_view(u, &plan.changes, &home)),
        market: plan
            .market
            .as_ref()
            .map(|m| market_view(m, &plan.kept, paths.copilot_settings(), &home)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines_in(doc: Doc, a: Value, b: Value) -> Vec<DiffLine> {
        let mut out = Vec::new();
        diff(
            &mut Vec::new(),
            Some(&a),
            Some(&b),
            &Ctx {
                home: &Display::new(std::path::Path::new("h")),
                doc,
            },
            &mut out,
        );
        out
    }

    fn lines(a: Value, b: Value) -> Vec<DiffLine> {
        lines_in(Doc::Settings, a, b)
    }

    /// The lock file shows the three values an update writes, whatever the
    /// skill is called, and only when they look like what they are; every
    /// other value stays masked, and the same keys elsewhere do too.
    #[test]
    fn the_lock_shows_its_three_values() {
        let h = "a".repeat(40);
        let g = "b".repeat(40);
        for skill in ["pdf", "my-token", "env", "args", "api_key"] {
            let before = json!({"version": 3, "skills": {skill: {
                "source": "o/SECRET-repo", "sourceUrl": "https://u:SECRET@github.com/o/r.git",
                "skillFolderHash": h, "updatedAt": "2026-01-02T03:04:05.678Z", "commit": g,
            }}});
            let mut after = before.clone();
            after["skills"][skill]["skillFolderHash"] = json!("c".repeat(40));
            after["skills"][skill]["updatedAt"] = json!("2026-11-29T10:00:00.000Z");
            after["skills"][skill]
                .as_object_mut()
                .unwrap()
                .remove("commit");
            after["skills"][skill]["source"] = json!("o/SECRET-other");
            let l = lines_in(Doc::SkillLock, before.clone(), after.clone());
            let by = |k: &str| l.iter().find(|d| d.key.ends_with(k)).unwrap().clone();
            assert_eq!(
                by("skillFolderHash").before,
                Some(format!("\"{h}\"")),
                "{skill}"
            );
            assert_eq!(
                by("skillFolderHash").after,
                Some(format!("\"{}\"", "c".repeat(40)))
            );
            assert_eq!(
                by("updatedAt").after.as_deref(),
                Some("\"2026-11-29T10:00:00.000Z\"")
            );
            assert_eq!(by("commit").before, Some(format!("\"{g}\"")));
            assert_eq!(by("commit").after, None);
            assert!(!format!("{l:?}").contains("SECRET"), "{skill}: {l:?}");
            // The same keys in a harness's settings stay masked.
            let l = lines_in(Doc::Settings, before, after);
            assert!(!format!("{l:?}").contains(&h), "{skill}: {l:?}");
        }
        // Values that do not look like a hash or a time stay masked.
        for (k, v) in [
            ("skillFolderHash", json!("ghp_SECRET0123456789")),
            ("commit", json!("SECRET")),
            ("updatedAt", json!("SECRET-2026-01-02")),
            ("skillFolderHash", json!(12345)),
        ] {
            let l = lines_in(
                Doc::SkillLock,
                json!({"skills": {"x": {}}}),
                json!({"skills": {"x": {k: v}}}),
            );
            assert_eq!(
                l[0].after.as_deref().map(|a| a.contains(MASK)),
                Some(true),
                "{k}: {l:?}"
            );
        }
        // Only directly under a skill.
        let l = lines_in(
            Doc::SkillLock,
            json!({"other": {"x": {}}}),
            json!({"other": {"x": {"commit": h}}}),
        );
        assert!(!format!("{l:?}").contains(&h), "{l:?}");
        assert!(is_time("2026-01-02T03:04:05Z") && is_time("2026-01-02T03:04:05+09:00"));
        assert!(!is_time("2026-01-02 03:04:05Z") && !is_time("2026-01-02"));
        assert!(is_hash(&"0123456789abcdefABCDEF".repeat(4)[..64]));
        assert!(!is_hash(&"a".repeat(41)));
    }

    #[test]
    fn folder_paths_are_relative_in_their_own_case() {
        let root = Path::new(r"C:\h\.agents\skills\pdf");
        assert_eq!(
            relative(root, Path::new(r"C:\h\.agents\skills\pdf\Scripts\Run.PY")),
            "Scripts/Run.PY"
        );
        assert_eq!(
            relative(root, Path::new(r"\\?\C:\H\.agents\skills\PDF\a\B.md")),
            "a/B.md"
        );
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
