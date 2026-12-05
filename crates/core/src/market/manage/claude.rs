//! Claude Code's marketplaces (stage M): `claude plugin marketplace add
//! --scope user --json -- <source>` and `claude plugin marketplace remove
//! --json -- <name>`, in `~/.acm/run`.
//!
//! An addition passes only a source of the input check ([`super::source`]).
//! A removal names a row of today's list ([`catalogs::read`]), never a name
//! the screen sent, and is made only for a registration of the person's own
//! (`user`, `knownOnly`) without installations in a project or local scope,
//! as the CLI would take those records away too (stage M's decision M4; the
//! row then has the command to run by hand). It goes without `--scope`:
//! with it, the CLI refuses a marketplace the user's settings do not declare
//! (measured).
//!
//! What a command left is checked by value (not by the order of the keys or
//! by bytes): `known_marketplaces.json`, the user's `settings.json` and
//! `installed_plugins.json` must hold what was expected, and nothing else
//! of them may differ (`lastUpdated` of the other records aside). The CLI
//! also writes its own state (`~/.claude.json`), which acm neither copies
//! nor checks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::cli::RunOutput;
use crate::market::catalogs;
use crate::market::model::{MarketSourceKind, Marketplace, MarketplaceLayer, MarketplaceSource};
use crate::market::text::github_repo_of;
use crate::model::{AssetsResponse, CliState, HarnessId, MarketCode, Scope};
use crate::paths::Paths;
use crate::safefs::{SafeFs, normalize};
use crate::scan::mcp::mask_urls_in;
use crate::scan::util::{Display, mask_user_dirs, strip_verbatim};
use crate::text::Text;
use crate::text::update::plugin_plan as pp;
use crate::update::OutcomeKind;
use crate::update::plugins::{is_network_path, read_settings};
use crate::write::engine::{
    self, CliCommand, Expect, MAX_FILE_BYTES, Outcome, Plan, PlanKind, Snap, WriteError,
};
use crate::write::subject::{MarketSubject, Subject};

use super::source::{self, SourceSpec};
use super::words::{self, fail, input, plan as say, reason, result};
use super::{
    Dependent, MarketAction, MarketBefore, MarketExpect, MarketNetwork, MarketPlanInfo,
    MarketPlanRequest, MarketRole, OtherProjects, PluginsFate, PredictedWrite, Readd, Verified,
    WriteChange,
};

const PROGRAM: &str = "claude";

/// The CLI's clone has 120 seconds of its own (measured).
const ADD_TIMEOUT: Duration = Duration::from_secs(180);

const REMOVE_TIMEOUT: Duration = Duration::from_secs(90);

/// Projects of `~/.claude.json` whose settings are read for a caution of a
/// removal (read only, on this PC's fixed drives; stage M's decision S7).
const MAX_PROJECTS: usize = 200;

/// The projects named in that caution.
const MAX_PROJECTS_SHOWN: usize = 5;

// ---- plans ------------------------------------------------------------------------

/// A plan for `req` (see [`super::plan`]): files only, nothing is started.
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
) -> Result<Plan, WriteError> {
    match req {
        MarketPlanRequest::Add {
            source, git_ref, ..
        } => {
            // The input first: a source that carries a token is refused in
            // the add form, whatever else keeps the plan from being made.
            let fs = SafeFs::new(paths);
            let spec = source::parse(paths, &fs, HarnessId::Claude, source, git_ref.as_deref())?;
            cli_ready(scan)?;
            plan_add(paths, &fs, spec)
        }
        MarketPlanRequest::Remove { marketplace_id, .. } => {
            cli_ready(scan)?;
            plan_remove(paths, marketplace_id)
        }
        MarketPlanRequest::List { .. } => Err(WriteError::Unsupported(words::list_copilot_only())),
    }
}

fn cli_ready(scan: &AssetsResponse) -> Result<(), WriteError> {
    match scan.cli.claude {
        CliState::Ready => Ok(()),
        CliState::Missing => Err(WriteError::CliStart {
            code: "cli_not_found",
            reason: reason::cli_missing(HarnessId::Claude.name()),
        }),
        CliState::Moved(var) => Err(WriteError::CliStart {
            code: "cli_unsupported",
            reason: words::cli_moved(var, PROGRAM),
        }),
    }
}

fn plan_add(paths: &Paths, fs: &SafeFs, spec: SourceSpec) -> Result<Plan, WriteError> {
    let files = Files::read(paths, fs)?;
    // A local source's name is known now; a remote one's is the CLI's.
    let name = spec.name().map(str::to_string);
    if let Some(name) = &name {
        source::check_unregistered(name, files.registered())?;
    }
    // Every name there is: an addition is offered for undoing only when
    // there was none of its name (stage M's decision P1-5).
    let listed = catalogs::read(paths, fs, HarnessId::Claude)
        .into_rows()
        .into_iter()
        .map(|row| row.facts.key)
        .chain(files.registered().map(str::to_string))
        .collect();
    let kept = vec![paths.claude_settings(), paths.claude_known_marketplaces()];
    let expect = MarketExpect {
        harness: HarnessId::Claude,
        action: MarketAction::Add,
        role: MarketRole::Run,
        name: name.clone(),
        source: Some(spec.clone()),
        force: false,
        fingerprint: String::new(),
        dependents: Vec::new(),
        gone: Vec::new(),
        watched: watched(paths),
        cleanup: Vec::new(),
        listed,
    };
    let info = MarketPlanInfo {
        harness: HarnessId::Claude,
        action: MarketAction::Add,
        name: name.clone(),
        force: false,
        source: Some(MarketplaceSource {
            kind: spec.kind(),
            shown: spec.shown().to_string(),
            git_ref: spec.git_ref().map(str::to_string),
            sub: None,
        }),
        source_read: Some(say::source_read(spec.kind())),
        writes: add_writes(paths, &files, &spec),
        plugins: Vec::new(),
        plugins_fate: None,
        other_projects: None,
        network: add_network(&spec),
        cautions: Vec::new(),
        cleanup: Vec::new(),
        cleanup_entries: Vec::new(),
        comments_lost: Vec::new(),
        no_readd: None,
    };
    let subject = MarketSubject {
        harness: HarnessId::Claude,
        action: MarketAction::Add,
        name,
        source_kind: Some(spec.kind()),
        source_shown: spec.shown().to_string(),
        readd: None,
        force: false,
        removed: Vec::new(),
    };
    let cmd = command(paths, add_args(&spec), expect, ADD_TIMEOUT)?;
    log::info!("Claude Code の marketplace の追加を計画しました");
    Ok(built(subject, cmd, kept, info))
}

fn plan_remove(paths: &Paths, id: &str) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    // Without this record there is no list to find the row in.
    strict(paths, &fs, &paths.claude_known_marketplaces())?;
    let row = catalogs::read(paths, &fs, HarnessId::Claude)
        .into_rows()
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| refused(MarketCode::NotFound, reason::not_found()))?;
    if !removable(&row) {
        let why = row
            .reason
            .clone()
            .unwrap_or_else(words::row::name_not_passable);
        return Err(refused(MarketCode::NotRemovable, why));
    }
    let name = row.facts.key.clone();
    let files = Files::read(paths, &fs)?;
    let dependents = files.dependents(&name);
    // The row says so too; checked again on what this plan was read from.
    if dependents
        .iter()
        .any(|d| matches!(d.scope, Some(Scope::Project | Scope::Local)))
    {
        return Err(refused(
            MarketCode::NotRemovable,
            reason::project_installs(),
        ));
    }
    // The recorded source, when it passes the input check: to add it again.
    let spec = row.facts.readd.as_ref().and_then(|r| {
        source::parse_recorded(paths, &fs, HarnessId::Claude, r.source(), r.git_ref()).ok()
    });
    let gone = row.facts.gone.clone();
    let kept = watched(paths);
    let no_readd = spec
        .is_none()
        .then(|| say::cannot_add_back(Some(&shown(paths, &paths.claude_known_marketplaces()))));
    let expect = MarketExpect {
        harness: HarnessId::Claude,
        action: MarketAction::Remove,
        role: MarketRole::Run,
        name: Some(name.clone()),
        source: spec.clone(),
        force: false,
        fingerprint: files.fingerprint(&name, &dependents),
        dependents: dependents.clone(),
        gone: gone.clone(),
        watched: watched(paths),
        cleanup: Vec::new(),
        listed: Vec::new(),
    };
    let others = other_projects(paths, &fs, &name);
    let info = MarketPlanInfo {
        harness: HarnessId::Claude,
        action: MarketAction::Remove,
        name: Some(name.clone()),
        force: false,
        source: Some(row.source.clone()),
        source_read: None,
        writes: remove_writes(paths, &files, &name, &dependents, &gone),
        plugins: dependents.clone(),
        plugins_fate: Some(PluginsFate::Uninstalled),
        cautions: remove_cautions(paths, &row, &dependents, others.as_ref()),
        other_projects: others,
        // No fetch, and no telemetry either (`crate::update::CLAUDE_ENV`).
        network: Vec::new(),
        cleanup: Vec::new(),
        cleanup_entries: Vec::new(),
        comments_lost: Vec::new(),
        no_readd,
    };
    let mut removed: Vec<String> = dependents.iter().map(|d| d.key.clone()).collect();
    removed.dedup();
    let subject = MarketSubject {
        harness: HarnessId::Claude,
        action: MarketAction::Remove,
        name: Some(name.clone()),
        source_kind: Some(row.source.kind),
        source_shown: row.source.shown.clone(),
        readd: spec.as_ref().map(|s| Readd::of(HarnessId::Claude, s)),
        force: false,
        removed,
    };
    let cmd = command(paths, remove_args(&name), expect, REMOVE_TIMEOUT)?;
    log::info!("Claude Code の marketplace「{name}」の削除を計画しました");
    Ok(built(subject, cmd, kept, info))
}

/// A registration acm removes: the person's own, which the row allows (its
/// records could be read, no project or local installation, a name the CLI
/// takes and no other that differs in case only).
fn removable(row: &Marketplace) -> bool {
    row.removable
        && matches!(
            row.layer,
            MarketplaceLayer::User | MarketplaceLayer::KnownOnly
        )
        && source::name_ok(HarnessId::Claude, &row.facts.key)
}

fn refused(code: MarketCode, reason: Text) -> WriteError {
    WriteError::Refused {
        code: code.as_str(),
        reason,
        paths: Vec::new(),
    }
}

fn built(
    subject: MarketSubject,
    cmd: CliCommand,
    kept: Vec<PathBuf>,
    info: MarketPlanInfo,
) -> Plan {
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
    .with_subject(Subject::Market(subject))
    .with_commands(vec![cmd])
    .with_kept(kept)
    .with_market(info)
}

/// The arguments of an addition. `--` ends the options (measured).
fn add_args(spec: &SourceSpec) -> Vec<String> {
    let mut args: Vec<String> = [
        "plugin",
        "marketplace",
        "add",
        "--scope",
        "user",
        "--json",
        "--",
    ]
    .map(str::to_string)
    .to_vec();
    args.push(spec.arg_with_ref());
    args
}

/// The arguments of a removal: no `--scope` (see the module docs).
fn remove_args(name: &str) -> Vec<String> {
    ["plugin", "marketplace", "remove", "--json", "--", name]
        .map(str::to_string)
        .to_vec()
}

fn command(
    paths: &Paths,
    args: Vec<String>,
    expect: MarketExpect,
    timeout: Duration,
) -> Result<CliCommand, WriteError> {
    let spec =
        crate::cli::resolve_in(PROGRAM, &paths.cli_search()).map_err(|e| WriteError::CliStart {
            code: crate::cli::RunError::Resolve(e.clone()).code(),
            reason: e.text(paths),
        })?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    Ok(CliCommand {
        harness: Some(HarnessId::Claude),
        program: PROGRAM.to_string(),
        args,
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: String::new(),
        expect: Expect::Market(Box::new(expect)),
        cwd: Some(paths.run_dir()),
        cwd_shown: Some(shown(paths, &paths.run_dir())),
        timeout: Some(timeout),
    })
}

/// `p` for the person: the `~` form, user folder names hidden.
fn shown(paths: &Paths, p: &Path) -> String {
    mask_user_dirs(&Display::new(paths.home()).path(p))
}

/// The files read before and after a command.
fn watched(paths: &Paths) -> Vec<PathBuf> {
    vec![
        paths.claude_settings(),
        paths.claude_known_marketplaces(),
        paths.claude_installed_plugins(),
    ]
}

/// The folder of the copies Claude Code keeps.
fn copies_dir(paths: &Paths) -> PathBuf {
    paths.claude_dir().join("plugins").join("marketplaces")
}

// ---- what the confirmation says ---------------------------------------------------

fn write_of(path: PathBuf, what: Text, change: WriteChange) -> PredictedWrite {
    PredictedWrite { path, what, change }
}

fn add_writes(paths: &Paths, files: &Files, spec: &SourceSpec) -> Vec<PredictedWrite> {
    let name = spec.name();
    let change = |there: bool| {
        if there {
            WriteChange::Edit
        } else {
            WriteChange::Create
        }
    };
    let mut out = vec![
        write_of(
            paths.claude_known_marketplaces(),
            say::claude_known_added(name),
            change(files.has_known),
        ),
        write_of(
            paths.claude_settings(),
            say::claude_settings_added(name),
            change(files.has_settings),
        ),
    ];
    // A folder or a file is read where it is: no copy (measured).
    let copy = match spec.kind() {
        MarketSourceKind::Github | MarketSourceKind::Git => Some(say::claude_clone()),
        MarketSourceKind::Url => Some(say::claude_download()),
        _ => None,
    };
    if let Some(what) = copy {
        out.push(write_of(copies_dir(paths), what, WriteChange::Create));
    }
    out.push(write_of(
        paths.claude_json(),
        say::claude_state(),
        WriteChange::Edit,
    ));
    out
}

fn remove_writes(
    paths: &Paths,
    files: &Files,
    name: &str,
    dependents: &[Dependent],
    gone: &[PathBuf],
) -> Vec<PredictedWrite> {
    let mut out = vec![write_of(
        paths.claude_known_marketplaces(),
        say::claude_known_removed(name),
        WriteChange::Edit,
    )];
    if files.declaration(name).is_some() || dependents.iter().any(|d| d.enabled.is_some()) {
        let mut what = say::claude_settings_removed(name);
        if files.has_saved_options(name) {
            what = Text::sentences([&what, &say::claude_options_removed(name)]);
        }
        out.push(write_of(paths.claude_settings(), what, WriteChange::Edit));
    } else if files.has_saved_options(name) {
        out.push(write_of(
            paths.claude_settings(),
            say::claude_options_removed(name),
            WriteChange::Edit,
        ));
    }
    if dependents.iter().any(|d| d.installed) {
        out.push(write_of(
            paths.claude_installed_plugins(),
            say::claude_installed_removed(name),
            WriteChange::Edit,
        ));
    }
    for copy in gone {
        out.push(write_of(
            copy.clone(),
            say::copy_removed(),
            WriteChange::Delete,
        ));
    }
    out.push(write_of(
        paths.claude_json(),
        say::claude_state(),
        WriteChange::Edit,
    ));
    out
}

/// What an addition connects to: nothing for a folder or a file.
fn add_network(spec: &SourceSpec) -> Vec<MarketNetwork> {
    // The URL passed the input check: no user information in it.
    let host_of = |url: &str| {
        url.split_once("://")
            .and_then(|(_, rest)| rest.split('/').next())
            .unwrap_or_default()
            .to_string()
    };
    let (host, what, by) = match spec.kind() {
        MarketSourceKind::Github => ("github.com".to_string(), say::net_claude_github(), "git"),
        MarketSourceKind::Git => (host_of(spec.arg()), say::net_claude_fetch(), "git"),
        MarketSourceKind::Url => (host_of(spec.arg()), say::net_claude_fetch(), PROGRAM),
        _ => return Vec::new(),
    };
    vec![MarketNetwork {
        host,
        what,
        by: by.to_string(),
    }]
}

fn remove_cautions(
    paths: &Paths,
    row: &Marketplace,
    dependents: &[Dependent],
    others: Option<&OtherProjects>,
) -> Vec<Text> {
    let mut out = Vec::new();
    // Claude Code's default (`claude-plugins-official` from Anthropic).
    if row.default {
        out.push(say::claude_official_removal());
        out.push(say::claude_may_add_again());
    }
    match row.source.kind {
        // A downloaded `marketplace.json` is no git copy: the predicted
        // writes name it.
        MarketSourceKind::Github | MarketSourceKind::Git => {
            if let Some(copy) = row.facts.gone.first() {
                out.push(say::git_copy_goes(&shown(paths, copy)));
            }
        }
        MarketSourceKind::Directory | MarketSourceKind::File => {
            out.push(say::source_folder_stays(&row.source.shown));
        }
        _ => {}
    }
    if !dependents.is_empty() {
        out.push(say::old_cache_goes());
        out.push(say::saved_options_may_go());
    }
    if let Some(o) = others {
        out.push(say::other_projects(o.count));
    }
    out
}

/// A folder of a project acm may look into: an absolute path on a fixed
/// drive of this PC. Nothing on a drive is opened before its type is known.
fn project_dir(key: &str) -> Option<PathBuf> {
    if is_network_path(key) {
        return None;
    }
    let plain = strip_verbatim(key.trim());
    let path = PathBuf::from(&plain);
    if !path.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    {
        match plain.as_bytes() {
            [d, b':', ..]
                if d.is_ascii_alphabetic()
                    && crate::scan::mcp::drive_is_local(d.to_ascii_uppercase()) => {}
            _ => return None,
        }
    }
    Some(path)
}

/// The projects of `~/.claude.json` (the first [`MAX_PROJECTS`] on this PC)
/// whose `.claude/settings.json` or `settings.local.json` declare `name` or
/// switch a plugin of it. Read only; what cannot be read is passed over.
fn other_projects(paths: &Paths, fs: &SafeFs, name: &str) -> Option<OtherProjects> {
    let data = fs.read_all(&paths.claude_json(), MAX_FILE_BYTES).ok()?;
    let state: Value = serde_json::from_slice(&data).ok()?;
    let projects = state.get("projects")?.as_object()?;
    let display = Display::new(paths.home());
    // The user's own settings are no project's (the home may be one).
    let own = normalize(&paths.claude_settings());
    let names_it = |v: &Value| {
        let keys = |field: &str| v.get(field).and_then(Value::as_object);
        keys("extraKnownMarketplaces")
            .is_some_and(|m| m.keys().any(|k| k.eq_ignore_ascii_case(name)))
            || keys("enabledPlugins").is_some_and(|m| m.keys().any(|k| of_market(k, name)))
    };
    let mut seen = BTreeSet::new();
    let (mut count, mut found) = (0u32, Vec::new());
    for dir in projects.keys().filter_map(|k| project_dir(k)) {
        if seen.len() == MAX_PROJECTS {
            break;
        }
        // The same folder written two ways is one project.
        if !seen.insert(normalize(&dir)) {
            continue;
        }
        let declares = ["settings.json", "settings.local.json"].iter().any(|f| {
            let file = dir.join(".claude").join(f);
            normalize(&file) != own
                && matches!(read_settings(fs, &display, &file), Ok(Some(v)) if names_it(&v))
        });
        if declares {
            count += 1;
            if found.len() < MAX_PROJECTS_SHOWN {
                found.push(dir);
            }
        }
    }
    (count > 0).then_some(OtherProjects {
        count,
        shown: found,
    })
}

// ---- the files ----------------------------------------------------------------------

/// `true` when `key` (`name@marketplace`) is a plugin of `market` (case
/// aside, as the installed plugins are counted).
fn of_market(key: &str, market: &str) -> bool {
    key.rsplit_once('@')
        .is_some_and(|(_, m)| m.eq_ignore_ascii_case(market))
}

/// The object of a state of a JSON file: `None` when it is not strict JSON
/// (or not an object), `Some(None)` when there is no file. `bom`: a byte
/// order mark in front is passed over (what a CLI left).
fn object_of(s: &Snap, bom: bool) -> Option<Option<Map<String, Value>>> {
    match s {
        Snap::Absent => Some(None),
        Snap::File(b) => {
            let b = match b.strip_prefix(b"\xEF\xBB\xBF") {
                Some(rest) if bom => rest,
                _ => b,
            };
            match serde_json::from_slice(b) {
                Ok(Value::Object(m)) => Some(Some(m)),
                _ => None,
            }
        }
        Snap::Link { .. } => None,
    }
}

fn not_strict(paths: &Paths, p: &Path) -> WriteError {
    let p = shown(paths, p);
    let why = reason::not_strict(&p, "JSON");
    WriteError::Parse(p, why)
}

/// A file acm needs as strict JSON to check the CLI's result (`None`: there
/// is none).
fn strict(paths: &Paths, fs: &SafeFs, p: &Path) -> Result<Option<Map<String, Value>>, WriteError> {
    engine::check_path(paths, fs, p, false)?;
    let snap = engine::snap_of(paths, fs, p)?;
    object_of(&snap, false).ok_or_else(|| not_strict(paths, p))
}

/// The three files of Claude Code a command is checked against.
struct Files {
    has_settings: bool,
    has_known: bool,
    settings: Map<String, Value>,
    known: Map<String, Value>,
    installed: Map<String, Value>,
}

impl Files {
    fn of(
        settings: Option<Map<String, Value>>,
        known: Option<Map<String, Value>>,
        installed: Option<Map<String, Value>>,
    ) -> Self {
        Files {
            has_settings: settings.is_some(),
            has_known: known.is_some(),
            settings: settings.unwrap_or_default(),
            known: known.unwrap_or_default(),
            installed: installed.unwrap_or_default(),
        }
    }

    /// The files as they are, for a plan.
    fn read(paths: &Paths, fs: &SafeFs) -> Result<Self, WriteError> {
        Ok(Files::of(
            strict(paths, fs, &paths.claude_settings())?,
            strict(paths, fs, &paths.claude_known_marketplaces())?,
            strict(paths, fs, &paths.claude_installed_plugins())?,
        ))
    }

    /// The files as [`super::precheck`] found them.
    fn before(paths: &Paths, before: &MarketBefore) -> Result<Self, WriteError> {
        let one = |p: PathBuf| {
            let snap = before.file(&p).ok_or_else(super::not_ours)?;
            object_of(snap, false).ok_or_else(|| not_strict(paths, &p))
        };
        Ok(Files::of(
            one(paths.claude_settings())?,
            one(paths.claude_known_marketplaces())?,
            one(paths.claude_installed_plugins())?,
        ))
    }

    /// The files as the CLI left them.
    fn after(paths: &Paths, fs: &SafeFs) -> Result<Self, WriteError> {
        let one = |p: PathBuf| {
            engine::snap_of(paths, fs, &p)
                .ok()
                .and_then(|s| object_of(&s, true))
                .ok_or_else(|| {
                    let p = shown(paths, &p);
                    cli_error("cli_unexpected", reason::not_strict(&p, "JSON"))
                })
        };
        Ok(Files::of(
            one(paths.claude_settings())?,
            one(paths.claude_known_marketplaces())?,
            one(paths.claude_installed_plugins())?,
        ))
    }

    /// The names registered or declared.
    fn registered(&self) -> impl Iterator<Item = &str> {
        let declared = self
            .settings
            .get("extraKnownMarketplaces")
            .and_then(Value::as_object);
        self.known
            .keys()
            .chain(declared.into_iter().flat_map(|m| m.keys()))
            .map(String::as_str)
    }

    /// The user's declaration of `name`.
    fn declaration(&self, name: &str) -> Option<&Value> {
        self.settings
            .get("extraKnownMarketplaces")?
            .as_object()?
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }

    /// Whether the user's `settings.json` holds saved options of a plugin of
    /// `name` (`pluginConfigs["plugin@name"]`).
    fn has_saved_options(&self, name: &str) -> bool {
        self.settings
            .get("pluginConfigs")
            .and_then(Value::as_object)
            .is_some_and(|c| c.keys().any(|k| of_market(k, name)))
    }

    /// What a removal of `name` takes along: the records of its plugins in
    /// `installed_plugins.json`, and the user's `enabledPlugins` entries of
    /// plugins of it (on or off, installed or not).
    fn dependents(&self, name: &str) -> Vec<Dependent> {
        let enabled = self
            .settings
            .get("enabledPlugins")
            .and_then(Value::as_object);
        let plugins = self.installed.get("plugins").and_then(Value::as_object);
        let mut out = Vec::new();
        let mut installed = BTreeSet::new();
        for (key, records) in plugins.into_iter().flatten() {
            if !of_market(key, name) {
                continue;
            }
            for record in records.as_array().into_iter().flatten() {
                installed.insert(key.as_str());
                let scope = match record.get("scope").and_then(Value::as_str) {
                    Some("project") => Scope::Project,
                    Some("local") => Scope::Local,
                    _ => Scope::User,
                };
                out.push(Dependent {
                    key: key.clone(),
                    scope: Some(scope),
                    project: record
                        .get("projectPath")
                        .and_then(Value::as_str)
                        .map(PathBuf::from),
                    enabled: enabled.and_then(|e| e.get(key)).and_then(Value::as_bool),
                    installed: true,
                });
            }
        }
        for (key, on) in enabled.into_iter().flatten() {
            if of_market(key, name) && !installed.contains(key.as_str()) {
                out.push(Dependent {
                    key: key.clone(),
                    scope: Some(Scope::User),
                    project: None,
                    enabled: on.as_bool(),
                    installed: false,
                });
            }
        }
        out.sort_by(|a, b| (&a.key, &a.project).cmp(&(&b.key, &b.project)));
        out
    }

    /// SHA-256 of what a removal was planned from: the record of `name`
    /// (without `lastUpdated`, which Claude Code moves on its own), its
    /// declaration and the dependents. The order of the keys does not count.
    fn fingerprint(&self, name: &str, dependents: &[Dependent]) -> String {
        let mut text = String::new();
        match self.known.get(name) {
            Some(r) => canonical(&unstamped(r), &mut text),
            None => text.push('-'),
        }
        text.push('\n');
        match self.declaration(name) {
            Some(d) => canonical(d, &mut text),
            None => text.push('-'),
        }
        for d in dependents {
            text.push('\n');
            text.push_str(&format!(
                "{:?}\0{:?}\0{:?}\0{:?}\0{}",
                d.key, d.scope, d.project, d.enabled, d.installed
            ));
        }
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// `v` written with the keys of its objects in order.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for k in keys {
                out.push_str(&Value::from(k.as_str()).to_string());
                out.push(':');
                canonical(&m[k], out);
                out.push(',');
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for v in a {
                canonical(v, out);
                out.push(',');
            }
            out.push(']');
        }
        v => out.push_str(&v.to_string()),
    }
}

/// A record of `known_marketplaces.json` without its time.
fn unstamped(record: &Value) -> Value {
    let mut v = record.clone();
    if let Some(o) = v.as_object_mut() {
        o.shift_remove("lastUpdated");
    }
    v
}

/// Takes the keys `drop` matches out of the object at `field`, and the
/// object itself once it is empty (an emptied holder that goes, or a new
/// empty one, is no change).
fn take_out(m: &mut Map<String, Value>, field: &str, drop: &dyn Fn(&str) -> bool) {
    let Some(holder) = m.get_mut(field).and_then(Value::as_object_mut) else {
        return;
    };
    holder.retain(|k, _| !drop(k));
    if holder.is_empty() {
        m.shift_remove(field);
    }
}

/// `true` when `after` is `before` with nothing but members of objects taken
/// out.
fn only_taken_out(before: &Value, after: &Value) -> bool {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|was| only_taken_out(was, v))),
        _ => before == after,
    }
}

/// Lets go what a removal of `market` may take of the saved options (the
/// confirmation says they may be deleted): `pluginConfigs` entries of its
/// plugins that are gone, or lack some of what they held. Applied to both
/// states before [`other_changes`] compares them; anything added or changed,
/// and every entry of another marketplace, still counts.
fn forget_saved_options(before: &mut Files, after: &mut Files, market: &str) {
    const FIELD: &str = "pluginConfigs";
    let Some(held) = before.settings.get(FIELD).and_then(Value::as_object) else {
        return;
    };
    let left = after.settings.get(FIELD).and_then(Value::as_object);
    let allowed: Vec<String> = held
        .iter()
        .filter(|(k, was)| {
            of_market(k, market)
                && left
                    .and_then(|o| o.get(k.as_str()))
                    .is_none_or(|now| only_taken_out(was, now))
        })
        .map(|(k, _)| k.clone())
        .collect();
    if allowed.is_empty() {
        return;
    }
    let drop = |k: &str| allowed.iter().any(|a| a == k);
    take_out(&mut before.settings, FIELD, &drop);
    take_out(&mut after.settings, FIELD, &drop);
}

/// The first of the three files in which something else than the entries of
/// the marketplace differs. `mine`: its key in `extraKnownMarketplaces` and
/// in `known_marketplaces.json`; `plugin`: a `name@marketplace` key that may
/// differ.
fn other_changes(
    paths: &Paths,
    before: &Files,
    after: &Files,
    mine: &dyn Fn(&str) -> bool,
    plugin: &dyn Fn(&str) -> bool,
) -> Option<PathBuf> {
    let settings = |f: &Files| {
        let mut v = f.settings.clone();
        take_out(&mut v, "extraKnownMarketplaces", mine);
        take_out(&mut v, "enabledPlugins", plugin);
        v
    };
    let known = |f: &Files| {
        f.known
            .iter()
            .filter(|(k, _)| !mine(k))
            .map(|(k, v)| (k.clone(), unstamped(v)))
            .collect::<Map<String, Value>>()
    };
    // A file with nothing but its version is as good as none.
    let installed = |f: &Files| {
        let mut v = f.installed.clone();
        take_out(&mut v, "plugins", plugin);
        if v.keys().all(|k| k == "version") {
            v.clear();
        }
        v
    };
    if settings(before) != settings(after) {
        Some(paths.claude_settings())
    } else if known(before) != known(after) {
        Some(paths.claude_known_marketplaces())
    } else if installed(before) != installed(after) {
        Some(paths.claude_installed_plugins())
    } else {
        None
    }
}

// ---- right before the command -----------------------------------------------------

/// The command is one [`plan`] makes: the arguments of its operation and
/// nothing else.
fn checked(cmd: &CliCommand, m: &MarketExpect) -> Result<(), WriteError> {
    let args = match (m.action, m.role, &m.source, &m.name) {
        (MarketAction::Add, MarketRole::Run, Some(spec), _) => add_args(spec),
        (MarketAction::Remove, MarketRole::Run, _, Some(name))
            if source::name_ok(HarnessId::Claude, name) =>
        {
            remove_args(name)
        }
        _ => return Err(super::not_ours()),
    };
    if cmd.args == args && !m.force {
        Ok(())
    } else {
        Err(super::not_ours())
    }
}

/// Claude Code's own checks right before the command: the files can still be
/// checked; a folder or a file to add is still the one planned and not
/// registered; a row to remove is still there, with the records and the
/// dependents the confirmation listed. Anything else is `stale`.
pub fn precheck(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    before: &MarketBefore,
) -> Result<(), WriteError> {
    checked(cmd, m)?;
    let files = Files::before(paths, before)?;
    let fs = SafeFs::new(paths);
    let records_changed = || WriteError::Stale(shown(paths, &paths.claude_known_marketplaces()));
    if m.action == MarketAction::Add {
        // A remote source: nothing of it is on this PC to look at again.
        let (Some(spec), Some(name)) = (&m.source, &m.name) else {
            return Ok(());
        };
        let same = source::parse(paths, &fs, HarnessId::Claude, spec.arg(), spec.git_ref())
            .is_ok_and(|now| {
                now.canonical() == spec.canonical() && now.name() == Some(name.as_str())
            });
        if !same {
            log::info!("追加する取得元が計画の後に変わりました");
            return Err(WriteError::Stale(spec.shown().to_string()));
        }
        return source::check_unregistered(name, files.registered()).map_err(|_| records_changed());
    }
    let name = m.name.as_deref().ok_or_else(super::not_ours)?;
    let still = catalogs::read(paths, &fs, HarnessId::Claude)
        .into_rows()
        .iter()
        .any(|row| row.facts.key == name && removable(row));
    if !still || files.fingerprint(name, &files.dependents(name)) != m.fingerprint {
        log::info!("marketplace「{name}」の記録が計画の後に変わりました");
        return Err(records_changed());
    }
    Ok(())
}

// ---- after the command ------------------------------------------------------------

/// The failure of a command after it ran (nothing is undone; the engine
/// adds the backup's place and the CLI's output).
fn cli_error(code: &'static str, reason: Text) -> WriteError {
    WriteError::Cli {
        code,
        reason,
        output: None,
        dir: String::new(),
    }
}

/// A string of the CLI's answer as acm shows it: addresses masked, the home
/// as `~`.
fn printed(paths: &Paths, s: &str) -> String {
    engine::home_shown(paths, &mask_urls_in(s))
}

/// The CLI's answer: the JSON object on the last line of its output
/// (`{"command":…,"outcome":"ok",…}`; a failure says `failureCode` and
/// `message`). A success has `ok` and exit 0.
fn answer(paths: &Paths, out: &RunOutput) -> Result<Value, WriteError> {
    let exit = |code: Option<i32>| {
        let reason = match code {
            Some(c) => pp::exit_code(PROGRAM, c),
            None => pp::exit_none(PROGRAM),
        };
        cli_error("cli_failed", reason)
    };
    let json = out
        .stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(Value::is_object);
    let Some(json) = json else {
        // Ended well (or cut off) without an answer acm can read.
        return Err(if out.code == Some(0) || out.truncated {
            cli_error("cli_unexpected", pp::no_answer(PROGRAM))
        } else {
            exit(out.code)
        });
    };
    match json.get("outcome").and_then(Value::as_str) {
        Some("ok") => {}
        Some("failed") => {
            let code = json.get("failureCode").and_then(Value::as_str);
            let message = json.get("message").and_then(Value::as_str).unwrap_or("");
            return Err(cli_error(
                "cli_failed",
                fail::claude(code, &printed(paths, message)),
            ));
        }
        _ => return Err(unknown_answer()),
    }
    if out.code != Some(0) {
        return Err(exit(out.code));
    }
    Ok(json)
}

fn unknown_answer() -> WriteError {
    cli_error("cli_unexpected", pp::unknown_answer(PROGRAM))
}

/// What the command left (see the module docs). A failure is not undone.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    checked(cmd, m)?;
    if m.action == MarketAction::Add {
        verify_add(paths, m, out, before)
    } else {
        verify_remove(paths, m, out, before)
    }
}

/// Whether a record's `source` is the one asked for (a git URL of GitHub
/// and `owner/repo` name the same repository).
fn same_source(record: &Value, spec: &SourceSpec) -> bool {
    let Some(src) = record.get("source") else {
        return false;
    };
    let of = |k: &str| src.get(k).and_then(Value::as_str);
    let kind = of("source");
    let trimmed = |u: &str| {
        let u = u.trim_end_matches('/');
        u.strip_suffix(".git").unwrap_or(u).to_ascii_lowercase()
    };
    let same_repo = |repo: &str| {
        let recorded = match kind {
            Some("github") => of("repo").map(str::to_string),
            Some("git") => of("url").and_then(github_repo_of),
            _ => None,
        };
        recorded.is_some_and(|r| r.eq_ignore_ascii_case(repo))
    };
    let same = match spec.kind() {
        MarketSourceKind::Github => same_repo(spec.arg()),
        MarketSourceKind::Git => {
            of("url").is_some_and(|u| trimmed(u) == trimmed(spec.arg()))
                || (kind == Some("github")
                    && github_repo_of(spec.arg()).is_some_and(|r| same_repo(&r)))
        }
        MarketSourceKind::Url => of("url") == Some(spec.arg()),
        MarketSourceKind::Directory | MarketSourceKind::File => {
            of("path").is_some_and(|p| normalize(Path::new(p)) == normalize(Path::new(spec.arg())))
        }
        _ => false,
    };
    same && of("ref") == spec.git_ref()
}

/// An addition: the CLI's answer names the marketplace; both
/// `known_marketplaces.json` and the user's declarations hold it; nothing
/// else changed. Whether it was there already is decided from the files, not
/// from the CLI's words (stage M's decision P2-14).
fn verify_add(
    paths: &Paths,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let spec = m.source.as_ref().ok_or_else(super::not_ours)?;
    let json = answer(paths, out)?;
    // The answer of an addition (measured), naming the marketplace.
    if json.get("command").and_then(Value::as_str) != Some("marketplace-add") {
        return Err(unknown_answer());
    }
    let Some(name) = json.get("marketplace").and_then(Value::as_str) else {
        return Err(unknown_answer());
    };
    if !source::name_ok(HarnessId::Claude, name) {
        let why = input::name_invalid(HarnessId::Claude, &printed(paths, name));
        return Err(cli_error("cli_unexpected", why));
    }
    if let Some(want) = m.name.as_deref()
        && want != name
    {
        return Err(cli_error("cli_unexpected", fail::name_differs(want, name)));
    }
    let fs = SafeFs::new(paths);
    let was = Files::before(paths, before)?;
    let now = Files::after(paths, &fs)?;
    let known = shown(paths, &paths.claude_known_marketplaces());
    let missing = |p: &str| cli_error("cli_failed", fail::not_recorded(p, name));
    let Some(record) = now.known.get(name) else {
        return Err(missing(&known));
    };
    let old = was.known.get(name);
    let already = old.is_some_and(|o| same_source(o, spec));
    let declared = |f: &Files| {
        f.settings
            .get("extraKnownMarketplaces")
            .and_then(|e| e.get(name))
            .is_some()
    };
    // One Claude Code had fetched without a declaration stays so when the
    // CLI changes nothing.
    let may_lack = already && !declared(&was);
    if !declared(&now) && !may_lack {
        return Err(missing(&shown(paths, &paths.claude_settings())));
    }
    let mut notes = Vec::new();
    if !already && let Some(old) = old {
        // The name was another source's. Unchanged: nothing was added.
        if old.get("source") == record.get("source") {
            return Err(cli_error("cli_failed", fail::source_differs(&known, name)));
        }
        notes.push(result::source_changed());
    }
    let mine = |k: &str| k == name;
    if let Some(p) = other_changes(paths, &was, &now, &mine, &|_| false) {
        let p = shown(paths, &p);
        return Err(cli_error("cli_unexpected", fail::other_values_changed(&p)));
    }
    let row = catalogs::read(paths, &fs, HarnessId::Claude)
        .into_rows()
        .into_iter()
        .find(|row| row.facts.key == name);
    // There was something of this name (the same source or another one):
    // removing the row would not undo this run, so an addition gets no id and
    // nothing offers that (stage M's decision P1-5).
    let had = was
        .registered()
        .chain(m.listed.iter().map(String::as_str))
        .any(|n| n.eq_ignore_ascii_case(name));
    // A success has no caution of its own (the screen says it): only what
    // changed besides is noted, as for the other harnesses.
    let kind = if already {
        if declared(&now) && !declared(&was) {
            notes.push(result::declaration_added(name));
        }
        OutcomeKind::AlreadyAdded
    } else {
        OutcomeKind::Added
    };
    Ok(Verified {
        notes,
        outcome: Some(Outcome {
            kind,
            from: None,
            to: None,
            name: Some(name.to_string()),
            marketplace_id: (already || !had)
                .then(|| row.map_or_else(|| catalogs::row_id(HarnessId::Claude, name), |r| r.id)),
            readd: None,
        }),
        checks_not_needed: false,
    })
}

/// A removal: no record, declaration, installation or switch of the
/// marketplace is left, and nothing else changed. A copy that is still there
/// is a caution (another program may hold it open).
fn verify_remove(
    paths: &Paths,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let name = m.name.as_deref().ok_or_else(super::not_ours)?;
    // The files say what was removed; the answer only that it ended well.
    answer(paths, out)?;
    let fs = SafeFs::new(paths);
    let mut was = Files::before(paths, before)?;
    let mut now = Files::after(paths, &fs)?;
    let left = |p: PathBuf| {
        let p = shown(paths, &p);
        cli_error("cli_failed", fail::still_recorded(&p, name))
    };
    if now.known.keys().any(|k| k.eq_ignore_ascii_case(name)) {
        return Err(left(paths.claude_known_marketplaces()));
    }
    let remaining = now.dependents(name);
    if remaining.iter().any(|d| d.installed) {
        return Err(left(paths.claude_installed_plugins()));
    }
    if now.declaration(name).is_some() || !remaining.is_empty() {
        return Err(left(paths.claude_settings()));
    }
    forget_saved_options(&mut was, &mut now, name);
    let mine = |k: &str| k.eq_ignore_ascii_case(name);
    let plugin = |k: &str| of_market(k, name);
    if let Some(p) = other_changes(paths, &was, &now, &mine, &plugin) {
        let p = shown(paths, &p);
        return Err(cli_error("cli_unexpected", fail::other_values_changed(&p)));
    }
    let notes = m
        .gone
        .iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .map(|p| result::copy_left(&shown(paths, p)))
        .collect();
    Ok(Verified {
        notes,
        outcome: Some(Outcome {
            kind: OutcomeKind::Removed,
            from: None,
            to: None,
            name: Some(name.to_string()),
            marketplace_id: Some(catalogs::row_id(HarnessId::Claude, name)),
            readd: m.source.as_ref().map(|s| Readd::of(HarnessId::Claude, s)),
        }),
        checks_not_needed: false,
    })
}
