//! Codex's marketplaces (stage M): `codex plugin marketplace add <source>
//! [--ref <ref>] --json` and `codex plugin marketplace remove <name>
//! --json`, in `~/.acm/run`. The CLI is the one on `PATH` only
//! (the decision M1 of stage M), and never "moved" (acm follows `CODEX_HOME`).
//!
//! A plan reads files only. What the CLI does, as openai/codex main says it
//! (`codex-rs/core-plugins/src/marketplace_add.rs`, `marketplace_add/`,
//! `marketplace_remove.rs`, `config/src/marketplace_edit.rs` and
//! `cli/src/marketplace_cmd.rs`, read 2026-12-06):
//!
//! - `add` records `[marketplaces.<name>]` (`source_type`, `source`, `ref`):
//!   `owner/repo` as `https://github.com/owner/repo.git`, a GitHub URL with
//!   `.git` added, a folder by its resolved path (`\\?\C:\…`). A git source
//!   is cloned to `$CODEX_HOME/.tmp/marketplaces/<name>`. When the same
//!   source is registered already it answers `alreadyAdded` (and may write
//!   the entry again).
//! - `remove` takes the entry (and an emptied `marketplaces` table) and the
//!   clone out. The plugins of the marketplace stay: their records in
//!   `config.toml` and their caches.
//! - With `--json` the answer is `{marketplaceName, installedRoot}` (and
//!   `alreadyAdded` for `add`); a failure is `Error: …` and exit 1.
//!
//! The result is checked by value: the entry says the source asked for (or
//! is gone), and every other value of `config.toml` is as it was.
//! Warnings on stderr of a run that ended with 0 are not failures.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::cli::{RunError, RunOutput};
use crate::market::catalogs::{self, through_link};
use crate::market::model::{MarketSourceKind, Marketplace, MarketplaceLayer, MarketplaceSource};
use crate::market::text::line;
use crate::model::{AssetsResponse, CliState, HarnessId, MarketCode, Scope};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize};
use crate::scan::mcp::mask_urls_in;
use crate::scan::util::{Display, mask_user_dirs, strip_verbatim};
use crate::text::update::plugin_plan as pp;
use crate::text::{Text, common};
use crate::update::OutcomeKind;
use crate::write::engine::{
    self, CliCommand, Expect, Outcome, Plan, PlanKind, Snap, WriteError, home_shown,
};
use crate::write::subject::{MarketSubject, Subject};

use super::source::{self, SourceSpec};
use super::{
    Dependent, MarketAction, MarketBefore, MarketExpect, MarketNetwork, MarketPlanInfo,
    MarketPlanRequest, MarketRole, PluginsFate, PredictedWrite, Readd, Verified, WriteChange,
    words,
};

const HARNESS: HarnessId = HarnessId::Codex;
const PROGRAM: &str = "codex";
/// `add` may clone a repository, and Codex sets no time limit on its git.
const ADD_TIMEOUT: Duration = Duration::from_secs(180);
const REMOVE_TIMEOUT: Duration = Duration::from_secs(90);
/// Largest `config.toml` and manifest read.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Characters of a CLI's message kept in a sentence.
const MAX_MESSAGE: usize = 400;
/// Where Codex asks for the account's settings when signed in (its default
/// backend; what it asks there was not measured).
const CODEX_BACKEND: &str = "chatgpt.com";
/// What git says when it could not sign in or was refused.
const SIGN_IN_MARKS: [&str; 9] = [
    "authentication failed",
    "could not read username",
    "could not read password",
    "terminal prompts disabled",
    "repository not found",
    "permission denied",
    "access denied",
    "returned error: 401",
    "returned error: 403",
];

/// Sentences of Codex alone (the shared ones are in [`words`]).
mod say {
    use crate::text;
    use crate::text::Text;

    pub fn cli_missing_add() -> Text {
        text!(
            "codex の CLI が見つからないため、acm からは追加できません。codex が PATH にあれば、ターミナルで codex plugin marketplace add を使って追加できます",
            "acm cannot add it because the codex CLI was not found. With codex on PATH, you can add it from a terminal with codex plugin marketplace add"
        )
    }

    /// `message` is the CLI's own, masked.
    pub fn failed(message: &str) -> Text {
        text!(
            "Codex が失敗を返しました: {message}",
            "Codex reported a failure: {message}",
            message = message,
        )
    }

    pub fn unreadable_after(file: &str) -> Text {
        text!(
            "codex の実行後に {file} を読めませんでした",
            "Could not read {file} after running codex",
            file = file,
        )
    }
}

/// `p` for the person: the `~` form, user folder names hidden.
fn shown(paths: &Paths, p: &Path) -> String {
    mask_user_dirs(&Display::new(paths.home()).path(p))
}

// ---- config.toml ------------------------------------------------------------------

fn parse_config(bytes: &[u8]) -> Option<toml::Table> {
    let text = std::str::from_utf8(bytes).ok()?;
    toml::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn not_toml(paths: &Paths, p: &Path) -> WriteError {
    let at = shown(paths, p);
    let why = common::invalid_toml(&at);
    WriteError::Parse(at, why)
}

/// `config.toml` as it is now (`None`: there is none). Never through a link.
fn read_config(paths: &Paths, fs: &SafeFs) -> Result<Option<toml::Table>, WriteError> {
    let p = paths.codex_config();
    engine::check_path(paths, fs, &p, false)?;
    match fs.read_all(&p, MAX_BYTES) {
        Ok(b) => parse_config(&b)
            .map(Some)
            .ok_or_else(|| not_toml(paths, &p)),
        Err(ReadError::NotFound) => Ok(None),
        Err(_) => {
            let at = shown(paths, &p);
            let why = common::read_failed(&at);
            Err(WriteError::Parse(at, why))
        }
    }
}

/// `config.toml` as it was right before the run (empty when there was none).
fn config_before(paths: &Paths, before: &MarketBefore) -> Result<toml::Table, WriteError> {
    let p = paths.codex_config();
    match before.file(&p) {
        Some(Snap::Absent) => Ok(toml::Table::new()),
        Some(Snap::File(b)) => parse_config(b).ok_or_else(|| not_toml(paths, &p)),
        // A link, or a command that does not watch the file.
        _ => Err(super::not_ours()),
    }
}

fn marketplaces(config: &toml::Table) -> Option<&toml::Table> {
    config.get("marketplaces").and_then(toml::Value::as_table)
}

fn entry_of<'c>(config: &'c toml::Table, name: &str) -> Option<&'c toml::Value> {
    marketplaces(config)?.get(name)
}

/// The registered names.
fn registered(config: &toml::Table) -> impl Iterator<Item = &str> {
    marketplaces(config)
        .into_iter()
        .flat_map(|t| t.keys().map(String::as_str))
}

/// `config` without `[marketplaces.<name>]`, nor an emptied `marketplaces`.
fn without_entry(config: &toml::Table, name: &str) -> toml::Table {
    let mut config = config.clone();
    if let Some(markets) = config
        .get_mut("marketplaces")
        .and_then(toml::Value::as_table_mut)
    {
        markets.remove(name);
        if markets.is_empty() {
            config.remove("marketplaces");
        }
    }
    config
}

// ---- the plugins of a marketplace -----------------------------------------------

/// The plugins installed from `name` (a name acm passes to the CLI, so one
/// folder): `[plugins."x@<name>"]` and `plugins/cache/<name>/x/`. Codex
/// keeps them all when the marketplace is removed.
fn dependents(paths: &Paths, config: &toml::Table, name: &str) -> Vec<Dependent> {
    let new = |key: String, enabled: Option<bool>| Dependent {
        key,
        scope: Some(Scope::User),
        project: None,
        enabled,
        installed: false,
    };
    // By lower-case plugin name.
    let mut out: BTreeMap<String, Dependent> = BTreeMap::new();
    let plugins = config.get("plugins").and_then(toml::Value::as_table);
    for (key, v) in plugins.into_iter().flatten() {
        let Some((plugin, market)) = key.rsplit_once('@') else {
            continue;
        };
        if plugin.is_empty() || !market.eq_ignore_ascii_case(name) {
            continue;
        }
        let enabled = v.get("enabled").and_then(toml::Value::as_bool);
        out.insert(plugin.to_lowercase(), new(key.clone(), enabled));
    }
    let cache = paths.codex_plugin_cache().join(name);
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        if folder.starts_with('.') || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        out.entry(folder.to_lowercase())
            .or_insert_with(|| new(format!("{folder}@{name}"), None))
            .installed = true;
    }
    out.into_values().collect()
}

/// SHA-256 of what a removal was planned from: the entry and its plugins.
fn fingerprint(entry: &toml::Value, dependents: &[Dependent]) -> String {
    let mut h = Sha256::new();
    h.update(b"codex-marketplace\0");
    h.update(serde_json::to_vec(entry).unwrap_or_default());
    for d in dependents {
        h.update([0u8]);
        h.update(d.key.as_bytes());
        let enabled = match d.enabled {
            Some(true) => 1,
            Some(false) => 2,
            None => 3,
        };
        h.update([0u8, enabled, u8::from(d.installed)]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// ---- the command ----------------------------------------------------------------

fn command(
    paths: &Paths,
    args: Vec<String>,
    expect: MarketExpect,
    asset_id: &str,
    timeout: Duration,
) -> Result<CliCommand, WriteError> {
    let spec =
        crate::cli::resolve_in(PROGRAM, &paths.cli_search()).map_err(|e| WriteError::CliStart {
            code: RunError::Resolve(e.clone()).code(),
            reason: e.text(paths),
        })?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    Ok(CliCommand {
        harness: Some(HARNESS),
        program: PROGRAM.to_string(),
        args,
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: asset_id.to_string(),
        expect: Expect::Market(Box::new(expect)),
        cwd: Some(paths.run_dir()),
        cwd_shown: Some(shown(paths, &paths.run_dir())),
        timeout: Some(timeout),
    })
}

/// `plugin marketplace add <source> [--ref <ref>] --json`
fn add_args(spec: &SourceSpec) -> Vec<String> {
    let mut args: Vec<String> = ["plugin", "marketplace", "add", spec.arg()]
        .map(str::to_string)
        .to_vec();
    if let Some(r) = spec.git_ref() {
        args.extend(["--ref".to_string(), r.to_string()]);
    }
    args.push("--json".to_string());
    args
}

/// `plugin marketplace remove <name> --json`
fn remove_args(name: &str) -> Vec<String> {
    ["plugin", "marketplace", "remove", name, "--json"]
        .map(str::to_string)
        .to_vec()
}

/// A source Codex clones with git.
fn is_git(kind: MarketSourceKind) -> bool {
    matches!(kind, MarketSourceKind::Github | MarketSourceKind::Git)
}

fn network(host: &str, what: Text, by: &str) -> MarketNetwork {
    MarketNetwork {
        host: host.to_string(),
        what,
        by: by.to_string(),
    }
}

/// What Codex itself may ask when it starts signed in.
fn network_of_codex() -> MarketNetwork {
    network(CODEX_BACKEND, words::plan::net_codex_maybe(), PROGRAM)
}

fn write_of(path: PathBuf, what: Text, change: WriteChange) -> PredictedWrite {
    PredictedWrite { path, what, change }
}

/// The helper programs Codex may make whenever it starts (`$CODEX_HOME/tmp`).
fn helpers(paths: &Paths) -> PredictedWrite {
    write_of(
        paths.codex_dir().join("tmp"),
        words::plan::codex_helpers(),
        WriteChange::Create,
    )
}

fn info(action: MarketAction, name: &str, source: MarketplaceSource) -> MarketPlanInfo {
    MarketPlanInfo {
        harness: HARNESS,
        action,
        name: (!name.is_empty()).then(|| name.to_string()),
        force: false,
        source: Some(source),
        source_read: None,
        writes: Vec::new(),
        plugins: Vec::new(),
        plugins_fate: None,
        other_projects: None,
        network: Vec::new(),
        cautions: Vec::new(),
        cleanup: Vec::new(),
        comments_lost: Vec::new(),
    }
}

fn expect(
    paths: &Paths,
    action: MarketAction,
    name: Option<String>,
    source: Option<SourceSpec>,
) -> MarketExpect {
    MarketExpect {
        harness: HARNESS,
        action,
        role: MarketRole::Run,
        name,
        source,
        force: false,
        fingerprint: String::new(),
        dependents: Vec::new(),
        gone: Vec::new(),
        watched: vec![paths.codex_config()],
        cleanup: Vec::new(),
        listed: Vec::new(),
    }
}

/// The plan of one command: it keeps a copy of `config.toml`.
fn build(paths: &Paths, subject: MarketSubject, cmd: CliCommand, info: MarketPlanInfo) -> Plan {
    let subject = Subject::Market(subject);
    Plan::new(
        PlanKind::Market,
        subject.title(),
        None,
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(subject)
    .with_commands(vec![cmd])
    .with_kept(vec![paths.codex_config()])
    .with_market(info)
}

// ---- plans ------------------------------------------------------------------------

/// A plan for `req` (see [`super::plan`]).
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
) -> Result<Plan, WriteError> {
    match req {
        MarketPlanRequest::Add {
            source, git_ref, ..
        } => plan_add(paths, scan.cli.codex, source, git_ref.as_deref()),
        MarketPlanRequest::Remove { marketplace_id, .. } => {
            plan_remove(paths, scan.cli.codex, marketplace_id)
        }
        MarketPlanRequest::List { .. } => Err(WriteError::Unsupported(words::list_copilot_only())),
    }
}

/// Why acm does not start `codex` (`missing`: when none is on `PATH`).
fn cli_ready(state: CliState, missing: Text) -> Result<(), WriteError> {
    match state {
        CliState::Ready => Ok(()),
        CliState::Missing => Err(WriteError::CliStart {
            code: "cli_not_found",
            reason: missing,
        }),
        CliState::Moved(var) => Err(WriteError::CliStart {
            code: "cli_unsupported",
            reason: words::cli_moved(var, PROGRAM),
        }),
    }
}

fn plan_add(
    paths: &Paths,
    cli: CliState,
    input: &str,
    git_ref: Option<&str>,
) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    let spec = source::parse(paths, &fs, HARNESS, input, git_ref)?;
    cli_ready(cli, say::cli_missing_add())?;
    let config = read_config(paths, &fs)?;
    // Known for a folder; a remote one is named by the CLI.
    let name = spec.name().map(str::to_string);
    if let (Some(name), Some(config)) = (&name, &config) {
        source::check_unregistered(name, registered(config))?;
    }

    let mut market = info(
        MarketAction::Add,
        name.as_deref().unwrap_or(""),
        MarketplaceSource {
            kind: spec.kind(),
            shown: spec.shown().to_string(),
            git_ref: spec.git_ref().map(str::to_string),
            sub: None,
        },
    );
    market.writes.push(write_of(
        paths.codex_config(),
        words::plan::codex_config_added(name.as_deref()),
        match config {
            Some(_) => WriteChange::Edit,
            None => WriteChange::Create,
        },
    ));
    if is_git(spec.kind()) {
        // The clone's folder is named after the marketplace, which Codex
        // reads from it: not known before the run.
        market.writes.push(write_of(
            paths.codex_installed_marketplaces(),
            words::plan::codex_clone(),
            WriteChange::Create,
        ));
        let host = match spec.kind() {
            MarketSourceKind::Github => Some("github.com".to_string()),
            _ => url::Url::parse(spec.arg())
                .ok()
                .and_then(|u| u.host_str().map(str::to_string)),
        };
        if let Some(host) = host {
            market
                .network
                .push(network(&host, words::plan::net_codex_clone(), "git"));
        }
    } else {
        market.network.push(network_of_codex());
    }
    market.writes.push(helpers(paths));

    let subject = MarketSubject {
        harness: HARNESS,
        action: MarketAction::Add,
        name: name.clone(),
        source_kind: Some(spec.kind()),
        source_shown: spec.shown().to_string(),
        readd: None,
        force: false,
        removed: Vec::new(),
    };
    let args = add_args(&spec);
    let expected = expect(paths, MarketAction::Add, name, Some(spec));
    let cmd = command(paths, args, expected, "", ADD_TIMEOUT)?;
    Ok(build(paths, subject, cmd, market))
}

fn refused(code: MarketCode, reason: Text) -> WriteError {
    WriteError::Refused {
        code: code.as_str(),
        reason,
        paths: Vec::new(),
    }
}

/// The row with this id, as the files are now.
fn row_of(paths: &Paths, fs: &SafeFs, id: &str) -> Option<Marketplace> {
    catalogs::read(paths, fs, HARNESS)
        .into_rows()
        .into_iter()
        .find(|r| r.id == id)
}

fn plan_remove(paths: &Paths, cli: CliState, id: &str) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    // A `config.toml` that cannot be read says so, not "not found".
    let config = read_config(paths, &fs)?.unwrap_or_default();
    let not_found = || refused(MarketCode::NotFound, words::reason::not_found());
    let row = row_of(paths, &fs, id).ok_or_else(not_found)?;
    // The user layer only, under a name acm passes to the CLI.
    let name = row.facts.key.clone();
    if row.layer != MarketplaceLayer::User || !row.removable || !source::name_ok(HARNESS, &name) {
        return Err(refused(
            MarketCode::NotRemovable,
            row.reason.unwrap_or_else(words::row::name_not_passable),
        ));
    }
    cli_ready(cli, words::reason::cli_missing_codex())?;
    let entry = entry_of(&config, &name).ok_or_else(not_found)?;
    // To add it again: only a recorded source that passes the input check.
    let readd =
        row.facts.readd.as_ref().and_then(|r| {
            source::parse_recorded(paths, &fs, HARNESS, r.source(), r.git_ref()).ok()
        });
    let plugins = dependents(paths, &config, &name);
    let git = entry.get("source_type").and_then(toml::Value::as_str) == Some("git");

    let mut market = info(MarketAction::Remove, &name, row.source.clone());
    market.writes.push(write_of(
        paths.codex_config(),
        words::plan::codex_config_removed(&name),
        WriteChange::Edit,
    ));
    for copy in &row.facts.gone {
        market.writes.push(write_of(
            copy.clone(),
            words::plan::copy_removed(),
            WriteChange::Delete,
        ));
        market
            .cautions
            .push(words::plan::git_copy_goes(&shown(paths, copy)));
    }
    market.writes.push(helpers(paths));
    if !git {
        market.cautions.push(words::plan::codex_folder_stays());
    }
    if !plugins.is_empty() {
        market.cautions.push(words::plan::codex_plugins_stay());
        market.plugins_fate = Some(PluginsFate::Kept);
    }
    market.plugins = plugins.clone();
    market.network.push(network_of_codex());

    let subject = MarketSubject {
        harness: HARNESS,
        action: MarketAction::Remove,
        name: Some(name.clone()),
        source_kind: Some(row.source.kind),
        source_shown: row.source.shown.clone(),
        readd: readd.as_ref().map(|s| Readd::of(HARNESS, s)),
        force: false,
        removed: Vec::new(),
    };
    // The registered name as it is written: Codex refuses another case.
    let args = remove_args(&name);
    let mut expected = expect(paths, MarketAction::Remove, Some(name), readd);
    expected.fingerprint = fingerprint(entry, &plugins);
    expected.dependents = plugins;
    expected.gone = row.facts.gone.clone();
    let cmd = command(paths, args, expected, &row.id, REMOVE_TIMEOUT)?;
    Ok(build(paths, subject, cmd, market))
}

// ---- right before the command ------------------------------------------------------

/// Codex's own checks right before the command (see [`super::precheck`]):
/// a removal's entry and plugins are as planned; a folder to add still has
/// that name and none is registered under it.
pub fn precheck(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    before: &MarketBefore,
) -> Result<(), WriteError> {
    let _ = cmd;
    let config = config_before(paths, before)?;
    let fs = SafeFs::new(paths);
    let config_changed = || WriteError::Stale(shown(paths, &paths.codex_config()));
    match m.action {
        MarketAction::Add => {
            // A remote source is the CLI's to judge.
            let Some(name) = &m.name else {
                return Ok(());
            };
            let spec = m.source.as_ref().ok_or_else(super::not_ours)?;
            let now = source::parse(paths, &fs, HARNESS, spec.arg(), spec.git_ref()).ok();
            if now.as_ref().and_then(SourceSpec::name) != Some(name.as_str()) {
                return Err(WriteError::Stale(spec.shown().to_string()));
            }
            if source::check_unregistered(name, registered(&config)).is_err() {
                return Err(config_changed());
            }
        }
        MarketAction::Remove => {
            let name = m.name.as_deref().ok_or_else(super::not_ours)?;
            let rows = catalogs::read(paths, &fs, HARNESS).into_rows();
            let still = rows
                .iter()
                .any(|r| r.layer == MarketplaceLayer::User && r.removable && r.facts.key == name);
            let same = still
                && entry_of(&config, name).is_some_and(|e| {
                    fingerprint(e, &dependents(paths, &config, name)) == m.fingerprint
                });
            if !same {
                return Err(config_changed());
            }
        }
        MarketAction::List => return Err(super::not_ours()),
    }
    Ok(())
}

// ---- after the command ---------------------------------------------------------------

/// A run that did not succeed (the engine adds the backup's place and the
/// CLI's output).
fn cli_error(code: &'static str, reason: Text) -> WriteError {
    WriteError::Cli {
        code,
        reason,
        output: None,
        dir: String::new(),
    }
}

fn unexpected(reason: Text) -> WriteError {
    cli_error("cli_unexpected", reason)
}

/// What the CLI said went wrong: from its last `Error:` line on.
fn error_message(stderr: &str) -> Option<String> {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.iter().rposition(|l| l.starts_with("Error:"))?;
    let all = lines[start..].join(" ");
    let message = all.trim_start_matches("Error:").trim();
    (!message.is_empty()).then(|| message.to_string())
}

/// The CLI did not end with 0.
fn failed(paths: &Paths, m: &MarketExpect, out: &RunOutput) -> WriteError {
    let reason = match (error_message(&out.stderr), out.code) {
        (Some(message), _) => {
            let message = mask_user_dirs(&mask_urls_in(&home_shown(paths, &message)));
            say::failed(&line(&message, MAX_MESSAGE))
        }
        (None, Some(code)) => pp::exit_code(PROGRAM, code),
        (None, None) => pp::exit_none(PROGRAM),
    };
    // No window asks for a password here: say how to sign in.
    let said = out.stderr.to_lowercase();
    let remote =
        m.action == MarketAction::Add && m.source.as_ref().is_some_and(|s| is_git(s.kind()));
    let reason = if remote && SIGN_IN_MARKS.iter().any(|mark| said.contains(mark)) {
        Text::sentences([&reason, &words::fail::sign_in_hint()])
    } else {
        reason
    };
    cli_error("cli_failed", reason)
}

/// The `--json` answer: the object `stdout` ends with.
fn answer(stdout: &str) -> Option<Map<String, Value>> {
    let text = stdout.trim_end();
    text.rmatch_indices('{')
        .find_map(|(i, _)| match serde_json::from_str::<Value>(&text[i..]) {
            Ok(Value::Object(o)) if o.contains_key("marketplaceName") => Some(o),
            _ => None,
        })
}

/// `url` as Codex records it: no trailing `/`, and `.git` on a GitHub one.
fn git_url(url: &str) -> String {
    let url = url.trim_end_matches('/');
    if url.starts_with("https://github.com/") && !url.ends_with(".git") {
        format!("{url}.git")
    } else {
        url.to_string()
    }
}

/// Whether `recorded` (`\\?\C:\…` too) is the folder `asked`, as written or
/// resolved. Only `asked`, which passed the input check, is looked at.
fn same_folder(recorded: &str, asked: &str) -> bool {
    let key = |p: &str| normalize(Path::new(&strip_verbatim(p)));
    let recorded = key(recorded);
    recorded == key(asked)
        || std::fs::canonicalize(asked).is_ok_and(|c| key(&c.to_string_lossy()) == recorded)
}

/// Whether the entry Codex wrote says the source asked for.
fn records(entry: &toml::Value, spec: &SourceSpec) -> bool {
    let get = |k: &str| entry.get(k).and_then(toml::Value::as_str);
    let (Some(ty), Some(recorded)) = (get("source_type"), get("source")) else {
        return false;
    };
    if get("ref") != spec.git_ref() {
        return false;
    }
    let arg = spec.arg();
    match spec.kind() {
        MarketSourceKind::Directory => ty == "local" && same_folder(recorded, arg),
        // `owner/repo`; one typed with `.git` is taken either way.
        MarketSourceKind::Github => {
            let url = format!("https://github.com/{arg}");
            ty == "git" && [format!("{url}.git"), git_url(&url)].contains(&git_url(recorded))
        }
        MarketSourceKind::Git => ty == "git" && git_url(recorded) == git_url(arg),
        _ => false,
    }
}

/// Whether the clone `root` holds a manifest, read where it is.
fn has_manifest(fs: &SafeFs, root: &Path) -> bool {
    catalogs::CODEX_FILES.iter().any(|rel| {
        let file = root.join(rel);
        !through_link(root, &file)
            && fs.read_all(&file, MAX_BYTES).is_ok_and(|b| {
                let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b);
                serde_json::from_slice::<Value>(b).is_ok_and(|v| v.is_object())
            })
    })
}

fn verified(kind: OutcomeKind, name: &str, readd: Option<Readd>) -> Verified {
    Verified {
        notes: Vec::new(),
        outcome: Some(Outcome {
            kind,
            from: None,
            to: None,
            name: Some(name.to_string()),
            marketplace_id: Some(catalogs::row_id(HARNESS, name)),
            readd,
        }),
    }
}

/// What a run that ended with 0 left, for the checks of its action.
struct After {
    before: toml::Table,
    now: toml::Table,
    /// `marketplaceName` of the answer.
    name: String,
    already: bool,
}

/// What the command left (see the module docs).
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let _ = cmd;
    if m.action == MarketAction::List {
        return Err(super::not_ours());
    }
    let before = config_before(paths, before)?;
    if out.code != Some(0) {
        return Err(failed(paths, m, out));
    }
    let json = answer(&out.stdout).ok_or_else(|| unexpected(pp::no_answer(PROGRAM)))?;
    let name = json
        .get("marketplaceName")
        .and_then(Value::as_str)
        .filter(|n| source::name_ok(HARNESS, n))
        .ok_or_else(|| unexpected(pp::unknown_answer(PROGRAM)))?
        .to_string();
    let fs = SafeFs::new(paths);
    let config = paths.codex_config();
    let unreadable = || unexpected(say::unreadable_after(&shown(paths, &config)));
    let now = match fs.read_all(&config, MAX_BYTES) {
        Ok(b) => parse_config(&b).ok_or_else(unreadable)?,
        Err(ReadError::NotFound) => toml::Table::new(),
        Err(_) => return Err(unreadable()),
    };
    let after = After {
        before,
        now,
        name,
        already: json.get("alreadyAdded").and_then(Value::as_bool) == Some(true),
    };
    match m.action {
        MarketAction::Add => verify_add(paths, &fs, m, &after),
        _ => verify_remove(paths, m, &after),
    }
}

/// Every value besides the entry of the marketplace is as it was.
fn others_same(paths: &Paths, after: &After) -> Result<(), WriteError> {
    if without_entry(&after.before, &after.name) == without_entry(&after.now, &after.name) {
        return Ok(());
    }
    let at = shown(paths, &paths.codex_config());
    Err(unexpected(words::fail::other_values_changed(&at)))
}

fn verify_add(
    paths: &Paths,
    fs: &SafeFs,
    m: &MarketExpect,
    after: &After,
) -> Result<Verified, WriteError> {
    let spec = m.source.as_ref().ok_or_else(super::not_ours)?;
    let name = after.name.as_str();
    if let Some(want) = &m.name
        && want != name
    {
        return Err(unexpected(words::fail::name_differs(want, name)));
    }
    let Some(entry) = entry_of(&after.now, name) else {
        return Err(cli_error("cli_failed", words::fail::not_added(PROGRAM)));
    };
    if !records(entry, spec) {
        let at = shown(paths, &paths.codex_config());
        return Err(unexpected(words::fail::source_differs(&at, name)));
    }
    others_same(paths, after)?;
    if is_git(spec.kind()) {
        let root = paths.codex_installed_marketplaces().join(name);
        if !has_manifest(fs, &root) {
            return Err(unexpected(words::fail::no_manifest(&shown(paths, &root))));
        }
    }
    // One registered before this run is never taken for this run's addition
    // (nothing offers to undo what was not done now).
    let kind = if after.already || entry_of(&after.before, name).is_some() {
        OutcomeKind::AlreadyAdded
    } else {
        OutcomeKind::Added
    };
    Ok(verified(kind, name, None))
}

fn verify_remove(paths: &Paths, m: &MarketExpect, after: &After) -> Result<Verified, WriteError> {
    let name = m.name.as_deref().ok_or_else(super::not_ours)?;
    if after.name != name {
        return Err(unexpected(pp::unknown_answer(PROGRAM)));
    }
    if entry_of(&after.now, name).is_some() {
        let at = shown(paths, &paths.codex_config());
        return Err(cli_error(
            "cli_failed",
            words::fail::still_recorded(&at, name),
        ));
    }
    others_same(paths, after)?;
    // A git marketplace's clone goes with it.
    let git = entry_of(&after.before, name)
        .and_then(|e| e.get("source_type"))
        .and_then(toml::Value::as_str)
        == Some("git");
    let clone = git.then(|| paths.codex_installed_marketplaces().join(name));
    let left = m
        .gone
        .iter()
        .chain(&clone)
        .find(|p| std::fs::symlink_metadata(p).is_ok());
    if let Some(left) = left {
        let at = shown(paths, left);
        return Err(unexpected(words::fail::copy_not_removed(&at)));
    }
    let readd = m.source.as_ref().map(|s| Readd::of(HARNESS, s));
    Ok(verified(OutcomeKind::Removed, name, readd))
}

/// Why the command did not run to its end: the runner's reason, and what
/// Codex's clone may leave when it is stopped partway (its staging folder
/// and the lock next to it).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, m: &MarketExpect, e: &RunError) -> Text {
    let _ = cmd;
    let cloning =
        m.action == MarketAction::Add && m.source.as_ref().is_some_and(|s| is_git(s.kind()));
    if !cloning || !matches!(e, RunError::Timeout(..)) {
        return e.text(paths);
    }
    let root = paths.codex_installed_marketplaces();
    let left = [".staging", ".staging.lock"].map(|n| shown(paths, &root.join(n)));
    Text::sentences([&e.text(paths), &words::fail::may_be_left(&left)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::has_japanese;

    #[test]
    fn the_sentences_read_in_both_languages() {
        for t in [
            say::cli_missing_add(),
            say::failed("x"),
            say::unreadable_after("~/.codex/config.toml"),
        ] {
            assert!(has_japanese(t.ja()), "{}", t.ja());
            assert!(!has_japanese(t.en()), "{}", t.en());
        }
    }

    #[test]
    fn the_answer_is_the_object_the_output_ends_with() {
        let out = "note {\"marketplaceName\":\"no\"}\n{\n  \"marketplaceName\": \"a\",\n  \"installedRoot\": null\n}\n";
        assert_eq!(answer(out).unwrap()["marketplaceName"], "a");
        assert!(answer("Added marketplace `a`.\n").is_none());
        assert!(answer("{\"marketplaceName\":\"a\"}\ndone\n").is_none());
        assert!(answer("{\"other\":1}").is_none());
    }

    #[test]
    fn the_message_starts_at_the_error_line() {
        let stderr = "WARNING: no PATH aliases\nError: git clone failed\nfatal: no\n";
        assert_eq!(error_message(stderr).unwrap(), "git clone failed fatal: no");
        assert_eq!(error_message("WARNING: x\n"), None);
    }

    #[test]
    fn a_github_url_is_recorded_with_git() {
        let with = "https://github.com/o/r.git";
        assert_eq!(git_url("https://github.com/o/r/"), with);
        assert_eq!(git_url(with), with);
        assert_eq!(git_url("https://h.example/r/"), "https://h.example/r");
    }
}
