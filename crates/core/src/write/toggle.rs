//! Switching an asset on or off, per harness (P4a).
//!
//! Each harness's own switch is used first (`docs/PLAN.md`, "P4a で確かめた
//! 無効の印"):
//!
//! | harness | skill | agent | command | MCP | plugin |
//! |---|---|---|---|---|---|
//! | Claude Code | `skillOverrides` `"off"` | `permissions.deny` `Agent(<name>)` | `skillOverrides` | local: `disabledMcpServers`, `.mcp.json`: `disabledMcpjsonServers`, user: moved to the ledger | next version (CLI) |
//! | Copilot | `disabledSkills` | moved | — | moved to the ledger | next version (CLI) |
//! | OpenCode | `permission.skill` `deny` (V2: `permissions`) | `agent.<name>.disable` (V2: `agents.<name>.disabled`) | moved | `enabled: false` (V2: `disabled: true`) | — |
//! | Codex | `[[skills.config]]` `enabled = false` | moved | moved | `enabled = false` | `[plugins."<key>"] enabled` |
//! | Strata | not in P4a (the app writes `state.json` back while it runs) |
//!
//! Switching on removes acm's mark (and the containers it needed that are
//! empty again), so off → on gives back the original bytes. When another
//! rule still keeps the asset off (an OpenCode wildcard, an older Codex rule),
//! an explicit "on" rule is added; the result is evaluated with the same
//! logic as the scan, and a plan that would not reach the requested state is
//! refused.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

use super::engine::{
    self, Change, CliCommand, Effect, Expect, Format, LinkKind, Plan, PlanKind, Role, Skipped,
    Snap, WriteError,
};
use super::jsonc_edit::{EditError, Seg, path_label};
use super::ledger::{self, Entry, Item as LedgerItem, Ledger};
use super::subject::{Subject, ToggleSubject};
use super::value_ops::JsonWork;
use crate::model::{
    Asset, AssetsResponse, CliFound, CliState, HarnessId, Kind, McpForm, Origin, Reader, Scope, Via,
};
use crate::paths::Paths;
use crate::safefs::{SafeFs, normalize, real_path};
use crate::scan::util::{Display, iso8601};
use crate::scan::{claude::denied_agent, codex, opencode, parse_toml};
use crate::text;
use crate::text::{Describe, Problem, Text};

/// `POST /api/plans`
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub asset_id: String,
    pub enabled: bool,
    /// Only these harnesses; all of them when absent.
    #[serde(default)]
    pub harnesses: Option<Vec<HarnessId>>,
}

/// Why no plan was made. The screen gets its [`Describe::problem`];
/// `Display` is the Japanese message (logs, tests).
#[derive(Debug)]
pub enum PlanError {
    NotFound,
    /// The asset is already in the requested state.
    Nothing(Text),
    /// acm does not switch it: one complete sentence per line.
    Refused(Vec<Text>),
    Write(WriteError),
}

impl PlanError {
    pub fn code(&self) -> &'static str {
        match self {
            PlanError::NotFound => "not_found",
            PlanError::Nothing(_) => "nothing_to_do",
            PlanError::Refused(_) => "not_switchable",
            PlanError::Write(e) => e.code(),
        }
    }

    /// Refused for one reason.
    pub fn refused(t: Text) -> Self {
        PlanError::Refused(vec![t])
    }
}

impl From<WriteError> for PlanError {
    fn from(e: WriteError) -> Self {
        PlanError::Write(e)
    }
}

impl Describe for PlanError {
    fn code(&self) -> &'static str {
        PlanError::code(self)
    }

    fn problem(&self) -> Problem {
        match self {
            PlanError::NotFound => Problem {
                lines: vec![
                    text!("この資産は見つかりません。", "This asset was not found."),
                    text!("一覧を読み直してください。", "Reload the list."),
                ],
                ..Problem::default()
            },
            PlanError::Nothing(t) => Problem::line(t.clone()),
            PlanError::Refused(v) => Problem {
                lines: v.iter().map(Text::as_sentence).collect(),
                ..Problem::default()
            },
            PlanError::Write(e) => e.problem(),
        }
    }
}

/// The Japanese message (`Describe::problem`'s, in one piece).
impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.problem().message().ja())
    }
}

impl std::error::Error for PlanError {}

// ---- sentences used in more than one place -----------------------------------------

fn strata() -> Text {
    text!(
        "Strata ではまだ切り替えられません(アプリが動いている間に設定を書き戻すため)",
        "acm cannot switch Strata yet (the app writes its settings back while it runs)"
    )
}

fn plugin_cli() -> Text {
    text!(
        "このプラグインは、acm では切り替えられません",
        "acm cannot switch this plugin"
    )
}

fn via_plugin() -> Text {
    text!(
        "プラグインに含まれるものは、プラグインごと切り替えます",
        "Part of a plugin: switch the whole plugin instead"
    )
}

fn bad_plugin_name() -> Text {
    text!(
        "プラグインの名前に使えない文字が含まれるため、CLI に渡しません",
        "The plugin’s name holds characters acm does not pass to the CLI"
    )
}

fn already_on() -> Text {
    text!("すでに有効です", "Already enabled")
}

fn already_off() -> Text {
    text!("すでに無効です", "Already disabled")
}

/// `p` (`~` form) is not there.
fn missing(p: &str) -> Text {
    text!("{p} がありません", "{p} does not exist", p = p)
}

/// The work for a file is JSON where TOML was expected, or the other way.
fn wrong_format() -> PlanError {
    PlanError::refused(text!(
        "形式が違います",
        "The file is not in the expected format"
    ))
}

/// Rewriting `p` (`~` form) would change more than the switched keys.
fn not_kept(p: &str) -> PlanError {
    PlanError::refused(text!(
        "{p} を書き換えると、変えるキー以外まで変わってしまいます(コメントや書式の位置のため)。安全に書き換えられないので、書き換えません",
        "Rewriting {p} would change more than the keys being switched (because of where its comments or formatting sit). It cannot be rewritten safely, so acm does not rewrite it",
        p = p,
    ))
}

fn config_file_unknown() -> PlanError {
    PlanError::refused(text!(
        "設定ファイルが分かりません",
        "acm cannot tell which settings file holds it"
    ))
}

fn config_unknown() -> PlanError {
    PlanError::refused(text!("設定が分かりません", "acm cannot find its settings"))
}

/// The second sentence of an edit refused for a missing place.
fn no_place() -> Text {
    text!(
        "書き換える場所が無いため、書き換えません。",
        "There is no place for the change, so acm does not rewrite the file."
    )
}

/// The second sentence of a JSON edit refused for the file's shape.
fn json_shape() -> Text {
    text!(
        "acm が印を書く場所が想定と違う形(1 つの値など)で書かれているため、書き換えません。",
        "The place acm writes its mark to has a shape it does not expect (such as a single value), so acm does not rewrite the file."
    )
}

/// The MCP server `server` is not among the settings any more.
fn server_gone(server: &str) -> PlanError {
    PlanError::refused(text!(
        "「{server}」が設定にありません",
        "“{server}” is not in the settings",
        server = server,
    ))
}

/// How one harness's switch is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    ClaudeSkill,
    ClaudeAgent,
    CopilotSkill,
    OpencodeSkill,
    OpencodeAgent,
    CodexSkill,
    ClaudeLocalMcp,
    ClaudeMcpJson,
    OpencodeMcp,
    CodexMcp,
    CodexPlugin,
    /// `claude plugin enable|disable <name@marketplace> --scope user`.
    ClaudePlugin,
    /// `copilot plugin enable|disable <name@marketplace>`.
    CopilotPlugin,
    /// Cut the entry out of its file into the ledger.
    StashMember,
    /// Move the file (or remove the link) into `~/.acm/disabled/`.
    StashFile,
    /// Put a moved item back.
    Unstash,
}

/// A command directly in `~/.claude/commands` (nested ones are named with
/// a prefix that acm has not verified).
fn top_level_command(seen: &Path) -> bool {
    let parent = seen.parent();
    parent
        .and_then(Path::file_name)
        .is_some_and(|n| n.eq_ignore_ascii_case("commands"))
        && parent
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case(".claude"))
}

fn seen_for(a: &Asset, h: HarnessId) -> Option<&PathBuf> {
    match &a.origin {
        Origin::Files { seen, .. } => seen.iter().find(|(x, _)| *x == h).map(|(_, p)| p),
        _ => None,
    }
}

/// `name@marketplace` made only of letters, digits and `._-` on both sides,
/// starting with a letter or digit (never an option, a path or a shell
/// word). The official CLIs get it as one argument.
pub fn valid_plugin_key(key: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p.starts_with(|c: char| c.is_ascii_alphanumeric())
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            && !p.contains("..")
    };
    match key.split_once('@') {
        Some((name, market)) => part(name) && part(market),
        None => false,
    }
}

fn method(a: &Asset, r: &Reader, cli: CliFound) -> Result<Method, Text> {
    if let Origin::Stashed { clash, .. } = &a.origin {
        if *clash {
            return Err(text!(
                "同じものが元の場所にもあるため、有効にできません",
                "The same item is in its original place too, so acm cannot enable it"
            ));
        }
        return Ok(Method::Unstash);
    }
    if r.harness == HarnessId::Strata {
        return Err(strata());
    }
    if r.via == Via::Plugin {
        return Err(via_plugin());
    }
    let h = r.harness;
    match a.kind {
        Kind::Plugin => match (h, &a.origin) {
            (HarnessId::Codex, Origin::Plugin { .. }) if r.enabled.is_some() => {
                Ok(Method::CodexPlugin)
            }
            (HarnessId::Codex, _) => Err(text!(
                "config.toml に記録が無いプラグインのため、切り替えられません",
                "config.toml has no record of this plugin, so acm cannot switch it"
            )),
            (HarnessId::Opencode, _) => Err(text!(
                "OpenCode のプラグインには無効の印がありません",
                "OpenCode has no setting that disables a plugin"
            )),
            (HarnessId::Claude | HarnessId::Copilot, Origin::Plugin { key, .. }) => {
                let claude = h == HarnessId::Claude;
                if a.scope != Scope::User {
                    return Err(text!(
                        "プロジェクト単位のプラグインは、まだ切り替えられません",
                        "acm cannot switch a project’s plugins yet"
                    ));
                }
                if !claude && !key.contains('@') {
                    return Err(text!(
                        "marketplace を通さずに入れたプラグインは、状態が config.json(acm は読まない)に記録されるため、切り替えた結果を確かめられません",
                        "A plugin installed without a marketplace keeps its state in config.json (which acm does not read), so acm cannot check the result of a switch"
                    ));
                }
                if !valid_plugin_key(key) {
                    return Err(bad_plugin_name());
                }
                let (state, label, program, dir) = if claude {
                    (cli.claude, "Claude Code", "claude", "~/.claude")
                } else {
                    (cli.copilot, "Copilot", "copilot", "~/.copilot")
                };
                match state {
                    CliState::Ready if claude => Ok(Method::ClaudePlugin),
                    CliState::Ready => Ok(Method::CopilotPlugin),
                    CliState::Missing => Err(text!(
                        "{label} の CLI({program})が見つかりません",
                        "The {label} CLI ({program}) was not found",
                        label = label,
                        program = program,
                    )),
                    CliState::Moved(var) => Err(text!(
                        "環境変数 {var} が設定されているため、CLI({program})が書く場所と acm が読む場所({dir})が食い違います。切り替えられません",
                        "The environment variable {var} is set, so the CLI ({program}) writes somewhere other than where acm reads ({dir}). acm cannot switch it",
                        var = var,
                        program = program,
                        dir = dir,
                    )),
                }
            }
            _ => Err(plugin_cli()),
        },
        _ if a.scope != Scope::User && a.kind != Kind::Mcp => Err(text!(
            "プロジェクト単位の資産は、まだ切り替えられません",
            "acm cannot switch a project’s assets yet"
        )),
        Kind::Skill => Ok(match h {
            HarnessId::Claude => Method::ClaudeSkill,
            HarnessId::Copilot => Method::CopilotSkill,
            HarnessId::Opencode => Method::OpencodeSkill,
            HarnessId::Codex => Method::CodexSkill,
            HarnessId::Strata => return Err(strata()),
        }),
        Kind::Command => match h {
            HarnessId::Claude => {
                if seen_for(a, h).is_some_and(|p| top_level_command(p)) {
                    Ok(Method::ClaudeSkill)
                } else {
                    Err(text!(
                        "フォルダーの中のコマンドは、名前の付け方を確かめていないため、まだ切り替えられません",
                        "acm cannot switch a command in a subfolder yet (it has not checked how those are named)"
                    ))
                }
            }
            HarnessId::Opencode | HarnessId::Codex => Ok(Method::StashFile),
            _ => Err(text!(
                "このハーネスのコマンドは、まだ切り替えられません",
                "acm cannot switch this harness’s commands yet"
            )),
        },
        Kind::Agent => match h {
            HarnessId::Claude => Ok(Method::ClaudeAgent),
            HarnessId::Opencode => match &a.origin {
                Origin::Files {
                    fm_disabled: true, ..
                } => Err(text!(
                    "ファイルの frontmatter(disable: true)で無効になっているため、acm では切り替えません",
                    "The file’s frontmatter (disable: true) disables it, so acm does not switch it"
                )),
                _ => Ok(Method::OpencodeAgent),
            },
            HarnessId::Copilot | HarnessId::Codex => Ok(Method::StashFile),
            HarnessId::Strata => Err(strata()),
        },
        Kind::Mcp => match &a.origin {
            Origin::Mcp {
                blocked: Some(why), ..
            } => Err(why.clone()),
            Origin::Mcp { form, .. } => match form {
                McpForm::ClaudeUser | McpForm::Copilot => Ok(Method::StashMember),
                McpForm::ClaudeLocal => Ok(Method::ClaudeLocalMcp),
                McpForm::ClaudeMcpJson => Ok(Method::ClaudeMcpJson),
                McpForm::OpencodeV1 | McpForm::OpencodeV2 => Ok(Method::OpencodeMcp),
                McpForm::Codex => Ok(Method::CodexMcp),
                McpForm::VsCode => Err(text!(
                    "VS Code の mcp.json は、まだ切り替えられません",
                    "acm cannot switch VS Code’s mcp.json yet"
                )),
                McpForm::Strata => Err(strata()),
            },
            _ => Err(text!(
                "切り替え方が分かりません",
                "acm does not know how to switch it"
            )),
        },
    }
}

/// Marks every reader with whether acm can switch it (no file access).
pub fn annotate(resp: &mut AssetsResponse) {
    let cli = resp.cli;
    for a in &mut resp.assets {
        let methods: Vec<Result<Method, Text>> =
            a.readers.iter().map(|r| method(a, r, cli)).collect();
        for (r, m) in a.readers.iter_mut().zip(methods) {
            match m {
                Ok(_) => {
                    r.switchable = true;
                    r.reason = None;
                }
                Err(reason) => {
                    r.switchable = false;
                    r.reason = Some(reason);
                }
            }
        }
    }
}

// ---- files being edited ----------------------------------------------------------

enum Body {
    Json {
        w: JsonWork,
        strict: bool,
    },
    Toml {
        doc: DocumentMut,
        value: Value,
        /// The file's own line ends (`toml_edit` writes `\n`).
        crlf: bool,
        bom: bool,
    },
}

struct Work {
    path: PathBuf,
    before: Snap,
    created: bool,
    body: Body,
}

/// What [`Builder::finish`] hands over: the changes, the notes and the
/// external commands.
type Finished = (Vec<Change>, Vec<Text>, Vec<CliCommand>);

struct Builder<'a> {
    paths: &'a Paths,
    fs: SafeFs,
    display: Display,
    works: Vec<Work>,
    /// Moves and links (not edited text).
    moves: Vec<Change>,
    ledger: Option<(Snap, Ledger)>,
    ledger_dirty: bool,
    notes: Vec<Text>,
    /// External commands (plugin switches by the official CLIs).
    commands: Vec<CliCommand>,
}

fn k(s: &str) -> Seg {
    Seg::key(s)
}

impl<'a> Builder<'a> {
    fn new(paths: &'a Paths) -> Self {
        Self {
            paths,
            fs: SafeFs::new(paths),
            display: Display::new(paths.home()),
            works: Vec::new(),
            moves: Vec::new(),
            ledger: None,
            ledger_dirty: false,
            notes: Vec::new(),
            commands: Vec::new(),
        }
    }

    fn shown(&self, p: &Path) -> String {
        self.display.path(p)
    }

    /// An edit of `path` that could not be made: what is in the file, then
    /// why acm leaves it (two sentences).
    fn edit_err(&self, path: &Path, e: EditError) -> PlanError {
        let p = self.shown(path);
        let (fact, why) = match e {
            // A text that no longer parses while it is edited, JSON or
            // JSONC alike (`load` names the format of a file as it was read).
            EditError::Parse => {
                return PlanError::Write(WriteError::Parse(
                    p,
                    text!("形式が正しくありません", "it is not in a valid format"),
                ));
            }
            EditError::Duplicate(at) => (
                text!(
                    "{p} の {at} に同じキーが 2 つ以上あります。",
                    "{at} appears more than once in {p}.",
                    p = p,
                    at = at,
                ),
                text!(
                    "どちらが使われているか決められないため、書き換えません。",
                    "acm cannot tell which one is used, so it does not rewrite the file."
                ),
            ),
            EditError::NotFound(at) => (
                text!(
                    "{p} の {at} が見つかりません。",
                    "{at} was not found in {p}.",
                    p = p,
                    at = at,
                ),
                no_place(),
            ),
            EditError::NotObject(at) => (
                text!(
                    "{p} の {at} がオブジェクトではありません。",
                    "{at} in {p} is not an object.",
                    p = p,
                    at = at,
                ),
                json_shape(),
            ),
            EditError::NotArray(at) => (
                text!(
                    "{p} の {at} が配列ではありません。",
                    "{at} in {p} is not an array.",
                    p = p,
                    at = at,
                ),
                json_shape(),
            ),
        };
        PlanError::Refused(vec![fact, why])
    }

    /// Index of the work for `path`, loading it on first use.
    fn load(&mut self, path: &Path, create_ok: bool, toml: bool) -> Result<usize, PlanError> {
        let key = normalize(path);
        if let Some(i) = self.works.iter().position(|w| normalize(&w.path) == key) {
            return Ok(i);
        }
        engine::check_path(self.paths, &self.fs, path, false)?;
        let before = engine::snap_of(self.paths, &self.fs, path)?;
        let (text, created) = match &before {
            Snap::File(b) => (
                String::from_utf8(b.clone()).map_err(|_| {
                    PlanError::Write(WriteError::Parse(
                        self.shown(path),
                        text!("UTF-8 ではありません", "not UTF-8"),
                    ))
                })?,
                false,
            ),
            Snap::Absent if create_ok => (if toml { String::new() } else { "{}".into() }, true),
            Snap::Absent => {
                return Err(PlanError::refused(missing(&self.shown(path))));
            }
            // `check_path` refuses links; a link that appeared since is
            // refused here too (never written through).
            Snap::Link { .. } => {
                return Err(PlanError::Write(WriteError::Link(text!(
                    "{p} はリンクのため書き込みません(リンク先を書き換えることになるため)",
                    "{p} is a link, so acm does not write it (that would rewrite what it points to)",
                    p = self.shown(path),
                ))));
            }
        };
        let body = if toml {
            let bom = text.starts_with('\u{feff}');
            let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let crlf_count = body.matches("\r\n").count();
            let crlf = crlf_count > 0;
            let mixed = body.matches('\r').count() != crlf_count
                || (crlf && body.matches('\n').count() != crlf_count);
            if mixed {
                return Err(PlanError::refused(text!(
                    "{p} は改行コード(CRLF と LF)が混ざっているため、書式を保てません。書き換えません",
                    "{p} mixes line ends (CRLF and LF), so acm cannot keep its format. acm does not rewrite it",
                    p = self.shown(path),
                )));
            }
            let normalized = if crlf {
                body.replace("\r\n", "\n")
            } else {
                body.to_string()
            };
            let doc: DocumentMut = normalized.parse().map_err(|_| {
                PlanError::Write(WriteError::Parse(
                    self.shown(path),
                    text!("TOML の形式が正しくありません", "not valid TOML"),
                ))
            })?;
            let value = parse_toml(text.as_bytes()).unwrap_or_else(|| json!({}));
            Body::Toml {
                doc,
                value,
                crlf,
                bom,
            }
        } else {
            // Read the way the scan reads it: OpenCode's configs and VS Code's
            // `mcp.json` are JSONC; every other file is plain JSON (no byte
            // order mark, no comments). A file the scan cannot read is not
            // switched.
            let jsonc_file = self
                .paths
                .opencode_configs()
                .iter()
                .chain(std::iter::once(&self.paths.vscode_mcp()))
                .any(|p| normalize(p) == key);
            if !jsonc_file && !created && serde_json::from_str::<Value>(&text).is_err() {
                return Err(PlanError::Write(WriteError::Parse(
                    self.shown(path),
                    text!(
                        "JSON として読めないので切り替えません。先頭の BOM やコメントも読めません",
                        "it cannot be read as JSON, so acm does not switch it. A byte order mark at the start or a comment cannot be read either"
                    ),
                )));
            }
            // Named the way the scan names it (`common::invalid_json`).
            let w = JsonWork::parse(&text).map_err(|e| match e {
                EditError::Parse => PlanError::Write(WriteError::Parse(
                    self.shown(path),
                    if jsonc_file {
                        text!("JSONC の形式が正しくありません", "it is not valid JSONC")
                    } else {
                        text!("JSON の形式が正しくありません", "it is not valid JSON")
                    },
                )),
                e => self.edit_err(path, e),
            })?;
            let strict = !jsonc_file
                || serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).is_ok();
            Body::Json { w, strict }
        };
        self.works.push(Work {
            path: path.to_path_buf(),
            before,
            created,
            body,
        });
        Ok(self.works.len() - 1)
    }

    fn json(&mut self, path: &Path, create_ok: bool) -> Result<usize, PlanError> {
        let i = self.load(path, create_ok, false)?;
        match self.works[i].body {
            Body::Json { .. } => Ok(i),
            Body::Toml { .. } => Err(wrong_format()),
        }
    }

    /// Runs `f` on the JSON work `i`, mapping edit errors to plan errors.
    fn with_json<T>(
        &mut self,
        i: usize,
        f: impl FnOnce(&mut JsonWork) -> Result<T, EditError>,
    ) -> Result<T, PlanError> {
        let path = self.works[i].path.clone();
        let Body::Json { w, .. } = &mut self.works[i].body else {
            return Err(wrong_format());
        };
        f(w).map_err(|e| self.edit_err(&path, e))
    }

    fn json_value(&self, i: usize) -> Value {
        match &self.works[i].body {
            Body::Json { w, .. } => w.value().clone(),
            Body::Toml { value, .. } => value.clone(),
        }
    }

    fn toml(&mut self, path: &Path) -> Result<usize, PlanError> {
        self.load(path, false, true)
    }

    /// Runs `f` on the TOML work `i`, mapping a shape it does not expect to
    /// a refusal of two sentences (what is in the file, why acm leaves it).
    fn with_toml<T>(
        &mut self,
        i: usize,
        f: impl FnOnce(&mut DocumentMut, &mut Value) -> Result<T, TomlShape>,
    ) -> Result<T, PlanError> {
        let path = self.works[i].path.clone();
        let Body::Toml { doc, value, .. } = &mut self.works[i].body else {
            return Err(wrong_format());
        };
        f(doc, value).map_err(|e| e.refusal(&self.display.path(&path)))
    }

    fn ledger(&mut self) -> Result<&mut Ledger, PlanError> {
        if self.ledger.is_none() {
            let path = self.paths.ledger_file();
            engine::check_path(self.paths, &self.fs, &path, false)?;
            let l = ledger::load(self.paths, &self.fs).map_err(PlanError::refused)?;
            self.ledger = Some(l);
        }
        self.ledger_dirty = true;
        Ok(&mut self.ledger.as_mut().expect("loaded above").1)
    }

    fn finish(self) -> Result<Finished, PlanError> {
        let mut config = Vec::new();
        for w in self.works {
            let shown = self.display.path(&w.path);
            let (after, format) = match &w.body {
                Body::Json { w: work, strict } => {
                    work.check(*strict).map_err(|_| not_kept(&shown))?;
                    let empty = work.value().as_object().is_some_and(Map::is_empty);
                    let after = if w.created && empty {
                        Snap::Absent
                    } else {
                        Snap::File(work.text().as_bytes().to_vec())
                    };
                    (after, Format::Json)
                }
                Body::Toml {
                    doc,
                    value,
                    crlf,
                    bom,
                } => {
                    let mut text = doc.to_string();
                    if *crlf {
                        text = text.replace('\n', "\r\n");
                    }
                    if *bom {
                        text.insert(0, '\u{feff}');
                    }
                    if parse_toml(text.as_bytes()).as_ref() != Some(value) {
                        return Err(not_kept(&shown));
                    }
                    (Snap::File(text.into_bytes()), Format::Toml)
                }
            };
            if after == w.before {
                continue;
            }
            config.push(Change {
                path: w.path,
                before: w.before,
                after,
                format,
                role: Role::Config,
                summary: None,
                warning: None,
            });
        }
        // New copies first, then the moved files, the settings, the removed
        // copies and the ledger last.
        let (creates, rest): (Vec<Change>, Vec<Change>) = self
            .moves
            .into_iter()
            .partition(|c| c.role == Role::Stash && matches!(c.before, Snap::Absent));
        let (files, removes): (Vec<Change>, Vec<Change>) =
            rest.into_iter().partition(|c| c.role == Role::File);
        let mut out = creates;
        out.extend(files);
        out.extend(config);
        out.extend(removes);
        if self.ledger_dirty
            && let Some((before, book)) = self.ledger
        {
            let after = Snap::File(ledger::to_bytes(&book));
            if after != before {
                let n = book.entries.len();
                let summary = if n == 1 {
                    text!(
                        "台帳を更新します({n} 件を記録)",
                        "Updates the ledger ({n} entry recorded)",
                        n = n,
                    )
                } else {
                    text!(
                        "台帳を更新します({n} 件を記録)",
                        "Updates the ledger ({n} entries recorded)",
                        n = n,
                    )
                };
                out.push(Change {
                    path: self.paths.ledger_file(),
                    before,
                    after,
                    format: Format::Json,
                    role: Role::Ledger,
                    summary: Some(summary),
                    warning: None,
                });
            }
        }
        Ok((out, self.notes, self.commands))
    }
}

// ---- TOML helpers -------------------------------------------------------------

/// How a TOML file is not shaped the way acm writes its mark. The keys are
/// dotted (`skills.config`) and the file's own.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TomlShape {
    /// Not there (or not a table where one is needed).
    Missing(String),
    NotTable(String),
    TopNotTable,
    /// Not an array of tables (`[[key]]`).
    NotArrayOfTables(String),
    NotArray(String),
}

impl TomlShape {
    /// The refusal for the file `p` (`~` form): what is in it, then why
    /// acm leaves it.
    fn refusal(&self, p: &str) -> PlanError {
        let fact = match self {
            TomlShape::Missing(key) => text!(
                "{p} の {key} が見つかりません。",
                "{key} was not found in {p}.",
                p = p,
                key = key,
            ),
            TomlShape::NotTable(key) => text!(
                "{p} の {key} が表ではありません。",
                "{key} in {p} is not a table.",
                p = p,
                key = key,
            ),
            TomlShape::TopNotTable => text!(
                "{p} の最上位が表ではありません。",
                "The top level of {p} is not a table.",
                p = p,
            ),
            TomlShape::NotArrayOfTables(key) => text!(
                "{p} の {key} が [[{key}]] の形ではありません。",
                "{key} in {p} is not written as [[{key}]].",
                p = p,
                key = key,
            ),
            TomlShape::NotArray(key) => text!(
                "{p} の {key} が配列ではありません。",
                "{key} in {p} is not an array.",
                p = p,
                key = key,
            ),
        };
        PlanError::Refused(vec![
            fact,
            text!(
                "acm が印を書く場所が想定と違う形で書かれているため、書き換えません。",
                "The place acm writes its mark to has a shape it does not expect, so acm does not rewrite the file."
            ),
        ])
    }
}

fn toml_table<'d>(
    doc: &'d mut DocumentMut,
    path: &[&str],
) -> Result<&'d mut dyn TableLike, TomlShape> {
    let mut t: &mut dyn TableLike = doc.as_table_mut();
    for (i, key) in path.iter().enumerate() {
        t = t
            .get_mut(key)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| TomlShape::Missing(path[..=i].join(".")))?;
    }
    Ok(t)
}

fn value_table<'v>(
    v: &'v mut Value,
    path: &[&str],
) -> Result<&'v mut Map<String, Value>, TomlShape> {
    let mut cur = v;
    for (i, key) in path.iter().enumerate() {
        cur = cur
            .get_mut(*key)
            .ok_or_else(|| TomlShape::Missing(path[..=i].join(".")))?;
    }
    cur.as_object_mut().ok_or_else(|| match path {
        [] => TomlShape::TopNotTable,
        _ => TomlShape::NotTable(path.join(".")),
    })
}

/// Sets a boolean, keeping the old value's spacing and comment.
fn toml_set_bool(t: &mut dyn TableLike, key: &str, b: bool) {
    match t.get_mut(key).and_then(Item::as_value_mut) {
        Some(v) => {
            let decor = v.decor().clone();
            *v = toml_edit::Value::from(b);
            *v.decor_mut() = decor;
        }
        None => {
            t.insert(key, toml_edit::value(b));
        }
    }
}

const SKILL_RULE_KEYS: [&str; 2] = ["name", "enabled"];

/// `skills`, `skills.config`: the keys of Codex's skill rules.
const SKILLS: &str = "skills";
const SKILLS_CONFIG: &str = "skills.config";

fn codex_rules(doc: &mut DocumentMut) -> Result<Option<&mut ArrayOfTables>, TomlShape> {
    let Some(skills) = doc.get_mut("skills") else {
        return Ok(None);
    };
    let skills = skills
        .as_table_like_mut()
        .ok_or_else(|| TomlShape::NotTable(SKILLS.into()))?;
    match skills.get_mut("config") {
        None => Ok(None),
        Some(Item::ArrayOfTables(a)) => Ok(Some(a)),
        Some(_) => Err(TomlShape::NotArrayOfTables(SKILLS_CONFIG.into())),
    }
}

/// `[[skills.config]]` of `doc`, which must be there.
fn codex_rules_there(doc: &mut DocumentMut) -> Result<&mut ArrayOfTables, TomlShape> {
    codex_rules(doc)?.ok_or_else(|| TomlShape::Missing(SKILLS_CONFIG.into()))
}

fn codex_push_rule(
    doc: &mut DocumentMut,
    value: &mut Value,
    name: &str,
    enabled: bool,
) -> Result<(), TomlShape> {
    if doc.get("skills").is_none() {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("skills", Item::Table(t));
    }
    let skills = doc
        .get_mut("skills")
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| TomlShape::NotTable(SKILLS.into()))?;
    if skills.get("config").is_none() {
        skills.insert("config", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    let Some(Item::ArrayOfTables(rules)) = skills.get_mut("config") else {
        return Err(TomlShape::NotArrayOfTables(SKILLS_CONFIG.into()));
    };
    let mut t = Table::new();
    t.insert("name", toml_edit::value(name));
    t.insert("enabled", toml_edit::value(enabled));
    rules.push(t);

    let obj = value.as_object_mut().ok_or(TomlShape::TopNotTable)?;
    let skills = obj
        .entry("skills")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| TomlShape::NotTable(SKILLS.into()))?;
    skills
        .entry("config")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| TomlShape::NotArray(SKILLS_CONFIG.into()))?
        .push(json!({"name": name, "enabled": enabled}));
    Ok(())
}

fn codex_remove_rule(doc: &mut DocumentMut, value: &mut Value, ix: usize) -> Result<(), TomlShape> {
    let rules = codex_rules_there(doc)?;
    rules.remove(ix);
    let now_empty = rules.is_empty();
    if now_empty {
        let skills = toml_table(doc, &["skills"])?;
        skills.remove("config");
        if skills.is_empty() {
            doc.remove("skills");
        }
    }
    let skills = value_table(value, &["skills"])?;
    let arr = skills
        .get_mut("config")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| TomlShape::NotArray(SKILLS_CONFIG.into()))?;
    arr.remove(ix);
    if arr.is_empty() {
        skills.shift_remove("config");
        if skills.is_empty() {
            value
                .as_object_mut()
                .ok_or(TomlShape::TopNotTable)?
                .shift_remove("skills");
        }
    }
    Ok(())
}

fn has_hash(r: Option<&toml_edit::RawString>) -> bool {
    r.and_then(|r| r.as_str()).is_some_and(|t| t.contains('#'))
}

/// `key` of `t` carries a comment: a line above it or at the end of its line.
fn toml_key_commented(t: &dyn TableLike, key: &str) -> bool {
    let above = t
        .key(key)
        .is_some_and(|k| has_hash(k.leaf_decor().prefix()));
    let after = t
        .get(key)
        .and_then(Item::as_value)
        .is_some_and(|v| has_hash(v.decor().suffix()));
    above || after
}

/// Rule `ix` of `[[skills.config]]` carries a comment (above its header, or
/// on one of its lines).
fn codex_rule_commented(doc: &mut DocumentMut, ix: usize) -> Result<bool, TomlShape> {
    let rules = codex_rules_there(doc)?;
    let t = rules
        .get(ix)
        .ok_or_else(|| TomlShape::Missing(SKILLS_CONFIG.into()))?;
    let header = has_hash(t.decor().prefix()) || has_hash(t.decor().suffix());
    Ok(header || t.iter().any(|(k, _)| toml_key_commented(t, k)))
}

/// Sets `enabled` of rule `ix` in place (its comments stay).
fn codex_set_rule(
    doc: &mut DocumentMut,
    value: &mut Value,
    ix: usize,
    on: bool,
) -> Result<(), TomlShape> {
    let gone = || TomlShape::Missing(SKILLS_CONFIG.into());
    let rules = codex_rules_there(doc)?;
    let t = rules.get_mut(ix).ok_or_else(gone)?;
    toml_set_bool(t, "enabled", on);
    value
        .get_mut("skills")
        .and_then(|s| s.get_mut("config"))
        .and_then(|c| c.get_mut(ix))
        .and_then(Value::as_object_mut)
        .ok_or_else(gone)?
        .insert("enabled".into(), json!(on));
    Ok(())
}

/// The plan reaches the requested state for Codex (evaluated like the scan).
fn codex_reaches(
    config: &Value,
    names: &[String],
    files: &[String],
    on: bool,
) -> Result<(), PlanError> {
    if codex::State::from_config(config).skill_enabled(names, files) == Some(on) {
        Ok(())
    } else {
        Err(PlanError::refused(text!(
            "Codex のほかの規則が優先されるため、切り替えられません",
            "Another Codex rule takes precedence, so acm cannot switch it"
        )))
    }
}

// ---- planning -------------------------------------------------------------------

fn names_of(a: &Asset) -> Vec<String> {
    let mut n = match &a.origin {
        Origin::Files { names, .. } => names.clone(),
        _ => Vec::new(),
    };
    if !n.contains(&a.name) {
        n.push(a.name.clone());
    }
    n
}

/// OpenCode's switches as the scan would read them from the edited files.
fn opencode_state(b: &Builder<'_>, files: &[usize]) -> opencode::State {
    let mut st = opencode::State::default();
    for i in files {
        if let Ok(cfg) = serde_json::from_value::<opencode::Config>(b.json_value(*i)) {
            st.absorb(&cfg);
        }
    }
    st
}

fn opencode_files(b: &mut Builder<'_>) -> Result<Vec<usize>, PlanError> {
    let mut out = Vec::new();
    for p in b.paths.opencode_configs() {
        if p.is_file() {
            out.push(b.json(&p, false)?);
        }
    }
    if out.is_empty() {
        return Err(PlanError::refused(text!(
            "OpenCode の設定ファイル(opencode.json / opencode.jsonc)がありません",
            "There is no OpenCode settings file (opencode.json / opencode.jsonc)"
        )));
    }
    Ok(out)
}

fn eq_off(v: Option<&Value>, word: &str) -> bool {
    v.and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case(word))
}

#[allow(clippy::too_many_lines)]
fn plan_one(
    b: &mut Builder<'_>,
    a: &Asset,
    h: HarnessId,
    m: Method,
    on: bool,
) -> Result<Option<bool>, PlanError> {
    let names = names_of(a);
    let name = a.name.clone();
    let paths = b.paths;
    match m {
        Method::ClaudeSkill => {
            let i = b.json(&paths.claude_settings(), true)?;
            let old = b
                .json_value(i)
                .get("skillOverrides")
                .and_then(|o| o.get(&name))
                .and_then(Value::as_str)
                .map(str::to_string);
            if !on && let Some(v) = old.filter(|v| !v.eq_ignore_ascii_case("off")) {
                b.notes.push(text!(
                    "Claude Code の「{name}」には skillOverrides の「{v}」があります。無効にすると「off」に置き換わり、有効に戻すと既定(on)になります",
                    "In Claude Code, skillOverrides has “{v}” for “{name}”. Disabling replaces it with “off”; enabling it again leaves the default (on)",
                    name = name,
                    v = v,
                ));
            }
            b.with_json(i, |w| {
                let at = [k("skillOverrides")];
                if on {
                    for n in &names {
                        let p = [k("skillOverrides"), k(n)];
                        if eq_off(w.get(&p), "off") {
                            w.remove(&at, n)?;
                        }
                    }
                    w.prune_empty(&at)
                } else {
                    w.ensure_object(&at)?;
                    w.set(&at, &name, json!("off"))
                }
            })?;
        }
        Method::ClaudeAgent => {
            let i = b.json(&paths.claude_settings(), true)?;
            b.with_json(i, |w| {
                let deny = [k("permissions"), k("deny")];
                if on {
                    let items = w
                        .get(&deny)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for (ix, v) in items.iter().enumerate().rev() {
                        let hit = v
                            .as_str()
                            .and_then(denied_agent)
                            .is_some_and(|n| names.iter().any(|x| x == n));
                        if hit {
                            w.remove_index(&deny, ix)?;
                        }
                    }
                    w.prune_empty(&deny)
                } else {
                    w.ensure_array(&[k("permissions")], "deny")?;
                    w.push(&deny, json!(format!("Agent({name})")))
                }
            })?;
        }
        Method::CopilotSkill => {
            let i = b.json(&paths.copilot_settings(), true)?;
            b.with_json(i, |w| {
                let list = [k("disabledSkills")];
                if on {
                    let items = w
                        .get(&list)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for (ix, v) in items.iter().enumerate().rev() {
                        if v.as_str().is_some_and(|s| names.iter().any(|n| n == s)) {
                            w.remove_index(&list, ix)?;
                        }
                    }
                    w.prune_empty(&list)
                } else {
                    w.ensure_array(&[], "disabledSkills")?;
                    w.push(&list, json!(name))
                }
            })?;
        }
        Method::OpencodeSkill => {
            let files = opencode_files(b)?;
            let target = *files.last().expect("not empty");
            let v2 = files.iter().rev().copied().find(|i| {
                b.json_value(*i)
                    .get("permissions")
                    .is_some_and(Value::is_array)
            });
            let rule =
                |effect: &str| json!({"action": "skill", "resource": name, "effect": effect});
            if on {
                for &i in &files {
                    b.with_json(i, |w| {
                        let skill = [k("permission"), k("skill")];
                        for n in &names {
                            let p = [k("permission"), k("skill"), k(n)];
                            if eq_off(w.get(&p), "deny") {
                                w.remove(&skill, n)?;
                            }
                        }
                        w.prune_empty(&skill)?;
                        let list = [k("permissions")];
                        let items = w
                            .get(&list)
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        for (ix, r) in items.iter().enumerate().rev() {
                            let s = |key: &str| r.get(key).and_then(Value::as_str);
                            let ours = s("action") == Some("skill")
                                && s("resource").is_some_and(|x| names.iter().any(|n| n == x))
                                && s("effect").is_some_and(|e| e.eq_ignore_ascii_case("deny"));
                            if ours {
                                w.remove_index(&list, ix)?;
                            }
                        }
                        Ok(())
                    })?;
                }
                if opencode_state(b, &files).skill_denied(&names) {
                    // Another rule (a wildcard) still denies it: allow it by name.
                    match v2 {
                        Some(i) => {
                            b.with_json(i, |w| w.push(&[k("permissions")], rule("allow")))?
                        }
                        None => b.with_json(target, |w| {
                            w.ensure_object(&[k("permission"), k("skill")])?;
                            w.set(&[k("permission"), k("skill")], &name, json!("allow"))
                        })?,
                    }
                    b.notes.push(text!(
                        "OpenCode では、ほかの規則が「{name}」を拒否しているため、名前で許可する規則を足します",
                        "In OpenCode, another rule denies “{name}”, so acm adds a rule that allows it by name",
                        name = name,
                    ));
                }
                if opencode_state(b, &files).skill_denied(&names) {
                    return Err(PlanError::refused(text!(
                        "OpenCode のほかの規則が優先されるため、有効にできません",
                        "Another OpenCode rule takes precedence, so acm cannot enable it"
                    )));
                }
            } else {
                if v2.is_none() {
                    let old = b
                        .json_value(target)
                        .get("permission")
                        .and_then(|p| p.get("skill"))
                        .and_then(|s| s.get(&name))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let Some(v) = old.filter(|v| !v.eq_ignore_ascii_case("deny")) {
                        b.notes.push(text!(
                            "OpenCode の「{name}」には permission.skill の「{v}」があります。無効にすると「deny」に置き換わり(末尾へ移ります)、有効に戻すとその規則は無くなります",
                            "In OpenCode, permission.skill has “{v}” for “{name}”. Disabling replaces it with “deny” (moved to the end); enabling it again removes that rule",
                            name = name,
                            v = v,
                        ));
                    }
                }
                match v2 {
                    Some(i) => b.with_json(i, |w| w.push(&[k("permissions")], rule("deny")))?,
                    None => b.with_json(target, |w| {
                        let permission = [k("permission")];
                        if w.get(&permission).is_some_and(|p| !p.is_object()) {
                            return Err(EditError::NotObject(path_label(&permission)));
                        }
                        let skill = [k("permission"), k("skill")];
                        if w.get(&skill).is_some_and(|p| !p.is_object()) {
                            return Err(EditError::NotObject(path_label(&skill)));
                        }
                        // The last matching rule wins: put it last.
                        if w.get(&[k("permission"), k("skill"), k(&name)]).is_some() {
                            w.remove(&skill, &name)?;
                        }
                        w.ensure_object(&skill)?;
                        w.set(&skill, &name, json!("deny"))
                    })?,
                }
                if !opencode_state(b, &files).skill_denied(&names) {
                    return Err(PlanError::refused(text!(
                        "OpenCode のほかの規則が優先されるため、無効にできません",
                        "Another OpenCode rule takes precedence, so acm cannot disable it"
                    )));
                }
            }
        }
        Method::OpencodeAgent => {
            let files = opencode_files(b)?;
            let target = *files.last().expect("not empty");
            if on {
                for &i in &files {
                    b.with_json(i, |w| {
                        for (map, key) in [
                            ("agent", "disable"),
                            ("mode", "disable"),
                            ("agents", "disabled"),
                        ] {
                            for n in &names {
                                let p = [k(map), k(n), k(key)];
                                if w.get(&p).and_then(Value::as_bool) == Some(true) {
                                    w.remove(&[k(map), k(n)], key)?;
                                    w.prune_empty(&[k(map), k(n)])?;
                                }
                            }
                        }
                        Ok(())
                    })?;
                }
            } else {
                let v2 = b
                    .json_value(target)
                    .get("agents")
                    .is_some_and(Value::is_object);
                let (map, key) = if v2 {
                    ("agents", "disabled")
                } else {
                    ("agent", "disable")
                };
                b.with_json(target, |w| {
                    w.ensure_object(&[k(map), k(&name)])?;
                    w.set(&[k(map), k(&name)], key, json!(true))
                })?;
            }
            if opencode_state(b, &files).agent_disabled(&names) == on {
                return Err(PlanError::refused(text!(
                    "OpenCode のほかの設定が優先されるため、切り替えられません",
                    "Another OpenCode setting takes precedence, so acm cannot switch it"
                )));
            }
        }
        Method::CodexSkill => {
            let i = b.toml(&paths.codex_config())?;
            let files: Vec<String> = seen_for(a, h)
                .into_iter()
                .flat_map(|p| {
                    let md = p.join("SKILL.md");
                    let mut v = vec![normalize(&md)];
                    if let Some(r) = real_path(&md) {
                        v.push(normalize(&r));
                    }
                    v
                })
                .collect();
            let enabled_now = |b: &Builder<'_>| {
                codex::State::from_config(&b.json_value(i)).skill_enabled(&names, &files)
            };
            if on {
                // acm's own rules (name + enabled = false only), newest first.
                let rules = b.json_value(i);
                let list = rules
                    .get("skills")
                    .and_then(|s| s.get("config"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for (ix, r) in list.iter().enumerate().rev() {
                    let obj = r.as_object();
                    let ours = obj.is_some_and(|o| {
                        o.keys().all(|key| SKILL_RULE_KEYS.contains(&key.as_str()))
                    }) && r
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|x| names.iter().any(|n| n == x))
                        && r.get("enabled").and_then(Value::as_bool) == Some(false);
                    if ours {
                        // A rule with a comment is kept: only its switch flips.
                        let commented = b.with_toml(i, |doc, _| codex_rule_commented(doc, ix))?;
                        if commented {
                            b.with_toml(i, |doc, v| codex_set_rule(doc, v, ix, true))?;
                        } else {
                            b.with_toml(i, |doc, v| codex_remove_rule(doc, v, ix))?;
                        }
                    }
                }
                if enabled_now(b) == Some(false) {
                    b.with_toml(i, |doc, v| codex_push_rule(doc, v, &name, true))?;
                    b.notes.push(text!(
                        "Codex では、ほかの規則が「{name}」を無効にしているため、有効にする規則を最後に足します",
                        "In Codex, another rule disables “{name}”, so acm adds a rule that enables it at the end",
                        name = name,
                    ));
                }
            } else {
                b.with_toml(i, |doc, v| codex_push_rule(doc, v, &name, false))?;
            }
            codex_reaches(&b.json_value(i), &names, &files, on)?;
        }
        Method::ClaudeLocalMcp | Method::ClaudeMcpJson => {
            let Origin::Mcp {
                name: server,
                project_key: Some(project),
                approved,
                ..
            } = &a.origin
            else {
                return Err(PlanError::refused(text!(
                    "プロジェクトが分かりません",
                    "acm cannot tell which project it belongs to"
                )));
            };
            // `/mcp`'s own switch: it names local and `.mcp.json` servers
            // alike (the `disabledMcpjsonServers` there is an older form that
            // Claude Code moves into the project's settings).
            let list = "disabledMcpServers";
            let i = b.json(&paths.claude_json(), false)?;
            let proj = [k("projects"), k(project)];
            b.with_json(i, |w| {
                let p = [k("projects"), k(project), k(list)];
                if on {
                    let items = w
                        .get(&p)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for (ix, v) in items.iter().enumerate().rev() {
                        if v.as_str() == Some(server.as_str()) {
                            w.remove_index(&p, ix)?;
                        }
                    }
                    Ok(())
                } else {
                    if !w.get(&proj).is_some_and(Value::is_object) {
                        return Err(EditError::NotFound(text!(
                            "projects[{project}]",
                            "projects[{project}]",
                            project = project,
                        )));
                    }
                    w.ensure_array(&proj, list)?;
                    w.push(&p, json!(server))
                }
            })?;
            if m == Method::ClaudeMcpJson && on && !approved {
                b.notes.push(text!(
                    "「{server}」は承認の記録が無いため、Claude Code が次に読み込むときに使うかどうかを尋ねます",
                    "“{server}” has no record of approval, so Claude Code will ask whether to use it the next time it loads it",
                    server = server,
                ));
                return Ok(None);
            }
        }
        Method::OpencodeMcp => {
            let Origin::Mcp {
                form,
                config,
                name: server,
                ..
            } = &a.origin
            else {
                return Err(config_file_unknown());
            };
            let i = b.json(config, false)?;
            let obj: Vec<Seg> = if *form == McpForm::OpencodeV2 {
                vec![k("mcp"), k("servers"), k(server)]
            } else {
                vec![k("mcp"), k(server)]
            };
            b.with_json(i, |w| {
                if on {
                    // `enabled: false` → `true` in place (OpenCode writes the
                    // key itself); a V2 `disabled: true` is removed.
                    let mut e = obj.clone();
                    e.push(k("enabled"));
                    if w.get(&e).and_then(Value::as_bool) == Some(false) {
                        w.set(&obj, "enabled", json!(true))?;
                    }
                    let mut d = obj.clone();
                    d.push(k("disabled"));
                    if w.get(&d).and_then(Value::as_bool) == Some(true) {
                        w.remove(&obj, "disabled")?;
                    }
                    Ok(())
                } else if *form == McpForm::OpencodeV2 {
                    w.set(&obj, "disabled", json!(true))
                } else {
                    w.set(&obj, "enabled", json!(false))
                }
            })?;
        }
        Method::CodexMcp => {
            let Origin::Mcp { name: server, .. } = &a.origin else {
                return Err(config_unknown());
            };
            let i = b.toml(&paths.codex_config())?;
            b.with_toml(i, |doc, v| {
                let t = toml_table(doc, &["mcp_servers", server])?;
                let vt = value_table(v, &["mcp_servers", server])?;
                if on {
                    // `enabled = false` with a comment stays as a line with
                    // its comment (`true`); a bare one is acm's mark, removed.
                    if toml_key_commented(t, "enabled") {
                        toml_set_bool(t, "enabled", true);
                        vt.insert("enabled".into(), json!(true));
                    } else {
                        t.remove("enabled");
                        vt.shift_remove("enabled");
                    }
                } else {
                    toml_set_bool(t, "enabled", false);
                    vt.insert("enabled".into(), json!(false));
                }
                Ok(())
            })?;
        }
        Method::CodexPlugin => {
            let Origin::Plugin { key, .. } = &a.origin else {
                return Err(config_unknown());
            };
            let i = b.toml(&paths.codex_config())?;
            b.with_toml(i, |doc, v| {
                let t = toml_table(doc, &["plugins", key])
                    .map_err(|_| TomlShape::Missing(format!("plugins.\"{key}\"")))?;
                toml_set_bool(t, "enabled", on);
                value_table(v, &["plugins", key])?.insert("enabled".into(), json!(on));
                Ok(())
            })?;
        }
        Method::ClaudePlugin | Method::CopilotPlugin => {
            let Origin::Plugin { key, .. } = &a.origin else {
                return Err(PlanError::refused(text!(
                    "プラグインの記録が分かりません",
                    "acm cannot find the plugin’s record"
                )));
            };
            if !valid_plugin_key(key) {
                return Err(PlanError::refused(bad_plugin_name()));
            }
            let claude = m == Method::ClaudePlugin;
            let file = if claude {
                paths.claude_settings()
            } else {
                paths.copilot_settings()
            };
            // What the CLI is expected to write (shown, and backed up).
            let i = b.json(&file, true)?;
            b.with_json(i, |w| {
                w.ensure_object(&[k("enabledPlugins")])?;
                w.set(&[k("enabledPlugins")], key, json!(on))
            })?;
            let verb = if on { "enable" } else { "disable" };
            let mut args = vec!["plugin".to_string(), verb.to_string(), key.clone()];
            if claude {
                args.extend(["--scope", "user", "--json"].map(String::from));
            }
            let program = if claude { "claude" } else { "copilot" };
            let spec = crate::cli::resolve_in(program, &paths.cli_search())
                .map_err(|e| PlanError::refused(e.text(paths)))?;
            let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
            b.commands.push(CliCommand {
                harness: Some(h),
                program: program.into(),
                args,
                resolved,
                runner,
                launch: CliCommand::launch_of(&spec),
                asset_id: a.id.clone(),
                expect: Expect::Switch {
                    file,
                    key: vec!["enabledPlugins".into(), key.clone()],
                    enabled: on,
                },
                // In acm's empty `~/.acm/run`, as the updates (P5d): not in
                // acm's own folder, which may be a project's (Claude Code
                // reads a project's settings there, Copilot asks whether
                // to trust the folder).
                cwd: Some(paths.run_dir()),
                cwd_shown: Some(Display::new(paths.home()).path(&paths.run_dir())),
                timeout: None,
            });
            // The screen says on its own that the command runs without a
            // shell and that a failed run is not undone; this says who
            // switches it and that the result is checked.
            b.notes.push(text!(
                "{h} の公式の CLI で切り替えます。acm は設定ファイルを書かず、実行の後に結果を確かめます",
                "The official {h} CLI switches it. acm does not write the settings file itself; it checks the result after the run",
                h = h,
            ));
        }
        Method::StashMember => {
            if on {
                return Err(PlanError::Nothing(already_on()));
            }
            let Origin::Mcp {
                config,
                name: server,
                ..
            } = &a.origin
            else {
                return Err(config_file_unknown());
            };
            let i = b.json(config, false)?;
            let at = [k("mcpServers")];
            let value = b
                .with_json(i, |w| Ok(w.get(&[k("mcpServers"), k(server)]).cloned()))?
                .ok_or_else(|| server_gone(server))?;
            let removed = b
                .with_json(i, |w| w.remove(&at, server))?
                .ok_or_else(|| server_gone(server))?;
            let entry = Entry {
                id: engine::new_id(),
                asset_id: a.id.clone(),
                kind: a.kind,
                harness: h,
                name: server.clone(),
                description: a.description.clone(),
                stashed_at: iso8601(std::time::SystemTime::now()).unwrap_or_default(),
                item: LedgerItem::JsonMember {
                    file: config.clone(),
                    object_path: vec!["mcpServers".into()],
                    key: server.clone(),
                    removed,
                    value,
                },
            };
            b.ledger()?.entries.push(entry);
            b.notes.push(text!(
                "{h} には、この MCP サーバーを全体で無効にする印がありません。設定から項目を外して ~/.acm/disabled/ledger.json に記録し、有効にするときに同じ場所へ戻します",
                "{h} has no setting that disables this MCP server everywhere. acm takes the entry out of the settings and records it in ~/.acm/disabled/ledger.json; enabling it puts it back in the same place",
                h = h,
            ));
        }
        Method::StashFile => {
            if on {
                return Err(PlanError::Nothing(already_on()));
            }
            let path = seen_for(a, h).cloned().ok_or_else(|| {
                PlanError::refused(text!(
                    "置き場所が分かりません",
                    "acm cannot tell where it is"
                ))
            })?;
            engine::check_path(paths, &b.fs, &path, true)?;
            let snap = engine::snap_of(paths, &b.fs, &path)?;
            let id = engine::new_id();
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| ledger::is_plain_name(n))
                .ok_or_else(|| {
                    PlanError::refused(text!(
                        "ファイル名が分かりません",
                        "acm cannot tell the file’s name"
                    ))
                })?;
            let item = match &snap {
                Snap::File(bytes) => {
                    let stored = paths.disabled_dir().join(&id).join(&file_name);
                    b.moves.push(Change {
                        path: stored,
                        before: Snap::Absent,
                        after: Snap::File(bytes.clone()),
                        format: Format::Raw,
                        role: Role::Stash,
                        summary: Some(text!(
                            "退避したファイルの置き場所(acm が管理)",
                            "Where the moved file is kept (managed by acm)"
                        )),
                        warning: None,
                    });
                    LedgerItem::File {
                        path: path.clone(),
                        stored: Some(file_name),
                        link_target: None,
                        link_kind: None,
                    }
                }
                Snap::Link { target, kind } => {
                    if *kind == LinkKind::File && !engine::can_create_file_links(paths) {
                        return Err(PlanError::refused(text!(
                            "この PC ではシンボリックリンクを作り直せないため、リンクを外せません(開発者モードか管理者の権限が要ります)",
                            "This PC cannot make the symbolic link again, so acm cannot remove it (Developer Mode or administrator rights are needed)"
                        )));
                    }
                    LedgerItem::File {
                        path: path.clone(),
                        stored: None,
                        link_target: Some(target.clone()),
                        link_kind: Some(*kind),
                    }
                }
                Snap::Absent => {
                    return Err(PlanError::refused(missing(&b.shown(&path))));
                }
            };
            b.moves.push(Change {
                path: path.clone(),
                before: snap,
                after: Snap::Absent,
                format: Format::Raw,
                role: Role::File,
                summary: None,
                warning: None,
            });
            let entry = Entry {
                id,
                asset_id: a.id.clone(),
                kind: a.kind,
                harness: h,
                name: a.name.clone(),
                description: a.description.clone(),
                stashed_at: iso8601(std::time::SystemTime::now()).unwrap_or_default(),
                item,
            };
            b.ledger()?.entries.push(entry);
            b.notes.push(text!(
                "{h} には、この種類を無効にする印がありません。ファイルを ~/.acm/disabled/ へ移し、有効にするときに元の場所へ戻します",
                "{h} has no setting that disables this kind. acm moves the file to ~/.acm/disabled/; enabling it puts it back where it was",
                h = h,
            ));
        }
        Method::Unstash => {
            if !on {
                return Err(PlanError::Nothing(already_off()));
            }
            let Origin::Stashed { entry, .. } = &a.origin else {
                return Err(PlanError::refused(text!(
                    "台帳の記録が分かりません",
                    "acm cannot find its entry in the ledger"
                )));
            };
            let book = b.ledger()?.clone();
            let e = book
                .entries
                .iter()
                .find(|x| &x.id == entry)
                .cloned()
                .ok_or_else(|| {
                    PlanError::refused(text!(
                        "台帳に記録がありません",
                        "The ledger has no entry for it"
                    ))
                })?;
            match &e.item {
                LedgerItem::JsonMember {
                    file,
                    object_path,
                    key,
                    removed,
                    value,
                } => {
                    let i = b.json(file, false)?;
                    let obj: Vec<Seg> = object_path.iter().map(|s| k(s)).collect();
                    b.with_json(i, |w| {
                        w.ensure_object(&obj)?;
                        let mut p = obj.clone();
                        p.push(k(key));
                        if w.get(&p).is_some() {
                            return Err(EditError::Duplicate(path_label(&[k(key)])));
                        }
                        w.restore(&obj, key, removed, value.clone())
                    })?;
                }
                LedgerItem::File {
                    path,
                    link_target,
                    link_kind,
                    ..
                } => {
                    engine::check_path(paths, &b.fs, path, true)?;
                    if engine::snap_of(paths, &b.fs, path)? != Snap::Absent {
                        return Err(PlanError::refused(text!(
                            "{p} に別のファイルがあるため、戻せません",
                            "Another file is at {p}, so acm cannot put it back",
                            p = b.shown(path),
                        )));
                    }
                    let after = match (e.stored_path(paths), link_target, link_kind) {
                        (Some(stored), _, _) => {
                            let snap = engine::snap_of(paths, &b.fs, &stored)?;
                            let Snap::File(bytes) = &snap else {
                                return Err(PlanError::refused(text!(
                                    "退避したファイルが見つかりません",
                                    "The moved file was not found"
                                )));
                            };
                            let bytes = bytes.clone();
                            b.moves.push(Change {
                                path: stored,
                                before: snap,
                                after: Snap::Absent,
                                format: Format::Raw,
                                role: Role::Stash,
                                summary: Some(text!(
                                    "退避したファイルを片付けます",
                                    "Removes the moved file from acm storage"
                                )),
                                warning: None,
                            });
                            Snap::File(bytes)
                        }
                        (None, Some(t), Some(kind)) => {
                            if *kind == LinkKind::File && !engine::can_create_file_links(paths) {
                                return Err(PlanError::refused(text!(
                                    "この PC ではシンボリックリンクを作れないため、戻せません(開発者モードか管理者の権限が要ります)",
                                    "This PC cannot make symbolic links, so acm cannot put it back (Developer Mode or administrator rights are needed)"
                                )));
                            }
                            Snap::Link {
                                target: t.clone(),
                                kind: *kind,
                            }
                        }
                        _ => {
                            return Err(PlanError::refused(text!(
                                "台帳の記録が壊れています",
                                "The ledger entry is broken"
                            )));
                        }
                    };
                    b.moves.push(Change {
                        path: path.clone(),
                        before: Snap::Absent,
                        after,
                        format: Format::Raw,
                        role: Role::File,
                        summary: None,
                        warning: None,
                    });
                }
            }
            b.ledger()?.entries.retain(|x| x.id != e.id);
        }
    }
    Ok(Some(on))
}

/// Plans `req` against the current scan (`scan` must be fresh).
pub fn plan_toggle(paths: &Paths, scan: &AssetsResponse, req: &Request) -> Result<Plan, PlanError> {
    let a = scan
        .assets
        .iter()
        .find(|a| a.id == req.asset_id)
        .ok_or(PlanError::NotFound)?;
    let mut b = Builder::new(paths);
    let mut effects = Vec::new();
    let mut skipped = Vec::new();
    let wanted = |h: HarnessId| req.harnesses.as_ref().is_none_or(|l| l.contains(&h));
    for r in a.readers.iter().filter(|r| wanted(r.harness)) {
        if r.enabled == Some(req.enabled) {
            continue;
        }
        match method(a, r, scan.cli) {
            Ok(m) => {
                let after = plan_one(&mut b, a, r.harness, m, req.enabled)?;
                effects.push(Effect {
                    harness: r.harness,
                    before: r.enabled,
                    after,
                    asset: None,
                });
            }
            Err(reason) => skipped.push(Skipped {
                harness: r.harness,
                reason,
            }),
        }
    }
    if effects.is_empty() {
        return Err(match skipped.first() {
            Some(s) => PlanError::refused(s.reason.clone()),
            None => PlanError::Nothing(if req.enabled {
                already_on()
            } else {
                already_off()
            }),
        });
    }
    let (changes, notes, commands) = b.finish()?;
    if changes.is_empty() {
        return Err(PlanError::Nothing(text!(
            "書き換えるものがありません",
            "Nothing to rewrite"
        )));
    }
    if let Err(e) = crate::write::engine::check_mixed(&changes, &commands) {
        return Err(PlanError::Refused(e.problem().lines));
    }
    let subject = Subject::Toggle(ToggleSubject {
        asset_name: a.name.clone(),
        harnesses: effects.iter().map(|e| e.harness).collect(),
        enabled: req.enabled,
    });
    Ok(Plan::new(
        PlanKind::Toggle,
        subject.title(),
        Some(a.id.clone()),
        Some(req.enabled),
        changes,
        effects,
        skipped,
        notes,
    )
    .with_subject(subject)
    .with_commands(commands))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan that would not reach the requested state is refused.
    #[test]
    fn codex_refuses_a_state_it_does_not_reach() {
        let cfg = json!({"skills": {"config": [{"name": "x", "enabled": false}]}});
        let names = vec!["x".to_string()];
        assert!(codex_reaches(&cfg, &names, &[], false).is_ok());
        let err = codex_reaches(&cfg, &names, &[], true).unwrap_err();
        assert_eq!(err.code(), "not_switchable");
        assert!(codex_reaches(&json!({}), &names, &[], true).is_ok());
        assert!(codex_reaches(&json!({}), &names, &[], false).is_err());
    }

    /// Every line in both languages: an English without Japanese, which is
    /// not the Japanese copied.
    fn both_languages(lines: &[Text]) {
        for l in lines {
            assert!(!l.ja().is_empty() && !l.en().is_empty(), "{l:?}");
            assert!(!crate::text::has_japanese(l.en()), "{l:?}");
            assert_ne!(l.ja(), l.en(), "{l:?}");
        }
    }

    fn refused_lines(e: PlanError) -> Vec<Text> {
        match e {
            PlanError::Refused(v) => v,
            other => panic!("not refused: {other:?}"),
        }
    }

    /// An edit that cannot be made is refused in two complete sentences:
    /// what is in the file, then why acm leaves it.
    #[test]
    fn edit_errors_are_two_sentences() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let b = Builder::new(&paths);
        let file = tmp.path().join(".copilot").join("settings.json");
        let at = path_label(&[k("disabledSkills")]);
        // The index of each variant (no wildcard: a new one fails here).
        let index = |e: &EditError| match e {
            EditError::Parse => 0,
            EditError::NotFound(_) => 1,
            EditError::NotObject(_) => 2,
            EditError::NotArray(_) => 3,
            EditError::Duplicate(_) => 4,
        };
        let samples = [
            EditError::Parse,
            EditError::NotFound(at.clone()),
            EditError::NotObject(at.clone()),
            EditError::NotArray(at.clone()),
            EditError::Duplicate(at.clone()),
        ];
        let seen: std::collections::BTreeSet<usize> = samples.iter().map(index).collect();
        assert_eq!(seen, (0..5).collect());
        for e in samples {
            let plan_err = b.edit_err(&file, e.clone());
            if e == EditError::Parse {
                assert_eq!(plan_err.code(), "parse");
                both_languages(&plan_err.problem().lines);
                continue;
            }
            let lines = refused_lines(plan_err);
            assert_eq!(lines.len(), 2, "{e:?}");
            both_languages(&lines);
            for l in &lines {
                assert!(l.ja().ends_with('。') && l.en().ends_with('.'), "{l:?}");
            }
            assert!(
                lines[0].en().contains("~/.copilot/settings.json"),
                "{lines:?}"
            );
        }
        // The Japanese reads as the one sentence it was before.
        let m = PlanError::Refused(refused_lines(
            b.edit_err(&file, EditError::Duplicate(at.clone())),
        ))
        .to_string();
        assert_eq!(
            m,
            "~/.copilot/settings.json の disabledSkills に同じキーが 2 つ以上あります。どちらが使われているか決められないため、書き換えません。"
        );
        // The top level has a name in each language.
        let top = refused_lines(b.edit_err(&file, EditError::NotObject(path_label(&[]))));
        assert!(top[0].ja().contains("(最上位)"), "{top:?}");
        assert!(top[0].en().starts_with("(top level) in "), "{top:?}");
    }

    /// A JSONC file that does not parse (OpenCode's `opencode.jsonc`) is
    /// named by its format, as the scan names it; a text that stops parsing
    /// while it is edited is not given one (it may be JSON or JSONC).
    #[test]
    fn a_broken_file_is_named_by_its_format() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let file = paths.opencode_configs()[1].clone();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{ \"mcp\": ").unwrap();
        let mut b = Builder::new(&paths);
        let shown = b.shown(&file);
        assert_eq!(shown, "~/.config/opencode/opencode.jsonc");

        let e = b.load(&file, false, false).unwrap_err();
        assert_eq!(e.code(), "parse");
        let m = e.problem().message();
        assert_eq!(
            m.ja(),
            "~/.config/opencode/opencode.jsonc を読めませんでした(JSONC の形式が正しくありません)。"
        );
        assert_eq!(
            m.en(),
            "Could not read ~/.config/opencode/opencode.jsonc (it is not valid JSONC)."
        );
        assert_eq!(
            m,
            crate::text::common::invalid_json(&shown, "JSONC").as_sentence(),
            "the scan's sentence"
        );

        let m = b.edit_err(&file, EditError::Parse).problem().message();
        assert_eq!(
            m.ja(),
            "~/.config/opencode/opencode.jsonc を読めませんでした(形式が正しくありません)。"
        );
        assert_eq!(
            m.en(),
            "Could not read ~/.config/opencode/opencode.jsonc (it is not in a valid format)."
        );
    }

    /// The same for a TOML file of an unexpected shape, every shape.
    #[test]
    fn toml_shapes_are_two_sentences() {
        let index = |s: &TomlShape| match s {
            TomlShape::Missing(_) => 0,
            TomlShape::NotTable(_) => 1,
            TomlShape::TopNotTable => 2,
            TomlShape::NotArrayOfTables(_) => 3,
            TomlShape::NotArray(_) => 4,
        };
        let samples = [
            TomlShape::Missing("mcp_servers.x".into()),
            TomlShape::NotTable(SKILLS.into()),
            TomlShape::TopNotTable,
            TomlShape::NotArrayOfTables(SKILLS_CONFIG.into()),
            TomlShape::NotArray(SKILLS_CONFIG.into()),
        ];
        let seen: std::collections::BTreeSet<usize> = samples.iter().map(index).collect();
        assert_eq!(seen, (0..5).collect());
        for s in &samples {
            let lines = refused_lines(s.refusal("~/.codex/config.toml"));
            assert_eq!(lines.len(), 2, "{s:?}");
            both_languages(&lines);
            assert!(lines[0].en().contains("~/.codex/config.toml"), "{lines:?}");
        }
        let lines = refused_lines(TomlShape::NotArrayOfTables(SKILLS_CONFIG.into()).refusal("~/c"));
        assert_eq!(
            lines[0].en(),
            "skills.config in ~/c is not written as [[skills.config]]."
        );
        // A shape found by the helpers themselves.
        let mut doc: DocumentMut = "skills = 1\n".parse().unwrap();
        assert_eq!(
            codex_rules(&mut doc).unwrap_err(),
            TomlShape::NotTable(SKILLS.into())
        );
        let mut v = json!({"a": 1});
        assert_eq!(
            value_table(&mut v, &["a"]).unwrap_err(),
            TomlShape::NotTable("a".into())
        );
        assert_eq!(
            value_table(&mut v, &["b", "c"]).unwrap_err(),
            TomlShape::Missing("b".into())
        );
        assert_eq!(
            value_table(&mut json!(1), &[]).unwrap_err(),
            TomlShape::TopNotTable
        );
    }

    /// The reasons acm cannot switch something, the sentences shared by
    /// several places and the CLI's note have their English.
    #[test]
    fn shared_sentences_have_english() {
        both_languages(&[
            strata(),
            plugin_cli(),
            via_plugin(),
            bad_plugin_name(),
            already_on(),
            already_off(),
            missing("~/a"),
            no_place(),
            json_shape(),
        ]);
        for e in [
            wrong_format(),
            not_kept("~/a"),
            config_file_unknown(),
            config_unknown(),
            server_gone("srv"),
        ] {
            both_languages(&refused_lines(e));
        }
    }
}
