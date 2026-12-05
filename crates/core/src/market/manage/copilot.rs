//! Copilot's marketplaces (stage M): `copilot plugin marketplace add
//! <source>`, `copilot plugin marketplace remove [--force] <name>` and its
//! own list (`copilot plugin marketplace list --json`, a plan too), in
//! `~/.acm/run`.
//!
//! The commands of each plan ([`plan`]):
//!
//! | plan | commands (time limit) |
//! |---|---|
//! | add | `add <source>[#ref]` (180 s), then, if needed, a check: `list --json` (45 s) |
//! | remove, no plugins | `remove <name>` (90 s) |
//! | remove with plugins | a check: `plugin list --json` (45 s), then `remove --force <name>` (90 s) |
//! | remove a row only the list has | `remove <name>` (90 s), then a check: `list --json` (45 s) |
//! | list | `list --json` (45 s) |
//!
//! `--force` is given only when the files say plugins are installed, and the
//! confirmation lists them: the check before it stops the removal (`stale`)
//! when Copilot counts another set (stage M's decision P1-3). The check after
//! an addition is run only when `settings.json` did not get the entry (P1-4:
//! Copilot then recorded it in its `config.json`, which acm never reads); once
//! the file shows the addition, the engine skips it
//! ([`Verified::checks_not_needed`]).
//!
//! Everything is checked by value against `~/.copilot/settings.json`, read
//! with comments allowed (the CLI rewrites the file and drops them: the
//! confirmation warns, S4).
//!
//! Copilot's CLI may clear the copies of plugins from directory marketplaces
//! on any command (stage M's decision P0-1): every plan says so and lists
//! them, and what it cleared is a caution, not a failure.
//! [`MarketExpect::cleanup`] holds both what may go: the `enabledPlugins`
//! keys (`name@marketplace`) and the copies
//! (`installed-plugins/<marketplace>/<plugin>`; a key never has a `/`).
//!
//! The answer to a list is not part of [`crate::write::engine::Applied`]:
//! the server takes it with [`take_answer`] right after the apply (before it
//! lets the write lock go) and holds it for 10 minutes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cli::{RunError, RunOutput};
use crate::model::{AssetsResponse, CliState, HarnessId, MarketCode, Scope};
use crate::paths::Paths;
use crate::safefs::{SafeFs, normalize};
use crate::scan::mcp::{mask_url, mask_urls_in};
use crate::scan::util::{Display, iso8601, mask_user_dirs};
use crate::text::update::{git_plan, plugin_plan as pp};
use crate::text::{Text, common};
use crate::update::OutcomeKind;
use crate::update::plugins::{copilot_directory_markets, is_copilot_directory_source};
use crate::write::engine::{
    self, CliCommand, Expect, Outcome, Plan, PlanKind, PluginsRefusal, Snap, WriteError,
};
use crate::write::subject::{MarketSubject, Subject};

use super::super::catalogs::{self, COPILOT_DEFAULT, CopilotGuard, CopilotListed};
use super::super::model::{
    CliListInfo, MarketSourceKind, Marketplace, MarketplaceLayer, MarketplaceSource,
};
use super::super::text::{github_repo_of, line};
use super::source::{self, SourceSpec};
use super::{
    Dependent, MarketAction, MarketBefore, MarketExpect, MarketNetwork, MarketPlanInfo,
    MarketPlanRequest, MarketRole, PluginsFate, PredictedWrite, Readd, Verified, WriteChange,
    words,
};

/// The time limit of an addition (it clones).
pub const ADD_TIMEOUT: Duration = Duration::from_secs(180);
/// The time limit of a removal.
pub const REMOVE_TIMEOUT: Duration = Duration::from_secs(90);
/// The time limit of a list (of marketplaces or of plugins).
pub const LIST_TIMEOUT: Duration = Duration::from_secs(45);

const PROGRAM: &str = "copilot";
const ADD: [&str; 3] = ["plugin", "marketplace", "add"];
const REMOVE: [&str; 3] = ["plugin", "marketplace", "remove"];
const LIST: [&str; 4] = ["plugin", "marketplace", "list", "--json"];
const PLUGIN_LIST: [&str; 3] = ["plugin", "list", "--json"];
/// The prefix of a copy in [`MarketExpect::cleanup`].
const COPY: &str = "installed-plugins/";
/// The line of Copilot's refusal that names the installed plugins.
const REFUSAL: &str = "Installed plugins from this marketplace:";
/// Entries of a list read at most.
const MAX_ENTRIES: usize = 500;
/// Characters of a name or a source kept from a list.
const MAX_NAME: usize = 128;
const MAX_SOURCE: usize = 512;
/// Names taken from a refusal at most.
const MAX_REFUSED: usize = 50;

// ---- the answer to a list ---------------------------------------------------------

/// What Copilot answered to a plan of [`MarketAction::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListAnswer {
    /// When it answered or failed (ISO 8601).
    pub ran_at: String,
    /// Its list, or why there is none (a failure of the command, an answer
    /// acm cannot read, a changed setting).
    pub result: Result<Vec<CopilotListed>, Text>,
}

impl ListAnswer {
    /// The `cliList` of the market's answer.
    pub fn info(&self) -> CliListInfo {
        CliListInfo {
            ran_at: self.ran_at.clone(),
            ok: self.result.is_ok(),
            problem: self.result.as_ref().err().cloned(),
        }
    }
}

/// The answers not yet taken, by home.
static ANSWERS: Mutex<BTreeMap<String, ListAnswer>> = Mutex::new(BTreeMap::new());

fn answers() -> MutexGuard<'static, BTreeMap<String, ListAnswer>> {
    ANSWERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The answer of the list applied last for this home, once. `None` when no
/// list ran to an answer or a failure (a stale plan, say).
pub fn take_answer(paths: &Paths) -> Option<ListAnswer> {
    answers().remove(&normalize(paths.home()))
}

fn keep_answer(paths: &Paths, result: Result<Vec<CopilotListed>, Text>) {
    let ran_at = iso8601(SystemTime::now()).unwrap_or_default();
    answers().insert(normalize(paths.home()), ListAnswer { ran_at, result });
}

// ---- reading ------------------------------------------------------------------------

fn shown(paths: &Paths, p: &Path) -> String {
    line(
        &mask_user_dirs(&Display::new(paths.home()).path(p)),
        MAX_SOURCE,
    )
}

/// `settings.json` as a value: `{}` when it is absent, comments and trailing
/// commas allowed; `None` when it is not a JSON object.
fn value_of(snap: &Snap) -> Option<Value> {
    match snap {
        Snap::Absent => Some(Value::Object(Default::default())),
        Snap::File(b) => {
            let text = std::str::from_utf8(b).ok()?;
            crate::scan::jsonc::parse(text.trim_start_matches('\u{feff}'))
                .ok()
                .filter(Value::is_object)
        }
        Snap::Link { .. } => None,
    }
}

fn unreadable(paths: &Paths) -> WriteError {
    let p = shown(paths, &paths.copilot_settings());
    WriteError::Parse(p.clone(), common::invalid_json(&p, "JSON"))
}

/// Whether JSON with comments has a comment (outside its strings).
fn has_comments(bytes: &[u8]) -> bool {
    let (mut in_string, mut escaped) = (false, false);
    for (i, &c) in bytes.iter().enumerate() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
        } else if c == b'"' {
            in_string = true;
        } else if c == b'/' && matches!(bytes.get(i + 1), Some(b'/' | b'*')) {
            return true;
        }
    }
    false
}

/// `settings.json` as a plan reads it.
struct Settings {
    value: Value,
    exists: bool,
    comments: bool,
}

fn read_settings(paths: &Paths, fs: &SafeFs) -> Result<Settings, WriteError> {
    let path = paths.copilot_settings();
    engine::check_path(paths, fs, &path, false)?;
    let snap = engine::snap_of(paths, fs, &path)?;
    let value = value_of(&snap).ok_or_else(|| unreadable(paths))?;
    Ok(Settings {
        value,
        exists: matches!(snap, Snap::File(_)),
        comments: matches!(&snap, Snap::File(b) if has_comments(b)),
    })
}

/// The members of `field` of the settings when it is an object.
fn object<'a>(settings: &'a Value, field: &str) -> impl Iterator<Item = (&'a String, &'a Value)> {
    settings
        .get(field)
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

fn markets(settings: &Value) -> impl Iterator<Item = (&String, &Value)> {
    object(settings, "extraKnownMarketplaces")
}

fn enabled(settings: &Value) -> impl Iterator<Item = (&String, &Value)> {
    object(settings, "enabledPlugins")
}

/// `name@marketplace`, split at the last `@`.
fn split_key(key: &str) -> Option<(&str, &str)> {
    key.rsplit_once('@')
}

/// `key` is a plugin of the marketplace `market`.
fn of_market(key: &str, market: &str) -> bool {
    split_key(key).is_some_and(|(_, m)| m.eq_ignore_ascii_case(market))
}

fn has_name(names: &[String], name: &str) -> bool {
    names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// The folders in `dir`, sorted (none when it cannot be read).
fn folders(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

// ---- what Copilot may clear -----------------------------------------------------------

/// What Copilot may clear on any command: the plugins of directory
/// marketplaces (those of `settings.json`, and those its own list said are
/// folders).
#[derive(Debug, Default)]
struct Clearable {
    /// `(marketplace, plugin)` of the copies under `installed-plugins`.
    copies: Vec<(String, String)>,
    /// `enabledPlugins` keys.
    entries: Vec<String>,
}

impl Clearable {
    fn find(paths: &Paths, settings: &Value, held: &[CopilotListed]) -> Clearable {
        let mut directory: Vec<String> = settings
            .get("extraKnownMarketplaces")
            .map(copilot_directory_markets)
            .unwrap_or_default();
        directory.extend(
            held.iter()
                .filter(|l| l.source.starts_with("Local: "))
                .map(|l| l.name.clone()),
        );
        let root = paths.copilot_installed_plugins();
        let mut copies = Vec::new();
        for m in folders(&root) {
            if m.starts_with(['_', '.']) || !has_name(&directory, &m) {
                continue;
            }
            for p in folders(&root.join(&m)) {
                copies.push((m.clone(), p));
            }
        }
        let entries = enabled(settings)
            .map(|(k, _)| k)
            .filter(|k| split_key(k).is_some_and(|(_, m)| has_name(&directory, m)))
            .cloned()
            .collect();
        Clearable { copies, entries }
    }

    /// As [`MarketExpect::cleanup`] holds it.
    fn expected(&self) -> Vec<String> {
        let copies = self.copies.iter().map(|(m, p)| format!("{COPY}{m}/{p}"));
        self.entries.iter().cloned().chain(copies).collect()
    }

    fn folders(&self, paths: &Paths) -> Vec<PathBuf> {
        let root = paths.copilot_installed_plugins();
        self.copies
            .iter()
            .map(|(m, p)| root.join(m).join(p))
            .collect()
    }
}

/// What of the announced clean-up happened, apart from what the removal of
/// `removed` takes away itself: its `enabledPlugins` keys, and the cautions.
fn cleared(
    paths: &Paths,
    m: &MarketExpect,
    before: &Value,
    after: &Value,
    removed: Option<&str>,
) -> (Vec<String>, Vec<Text>) {
    let (mut copies, mut entries) = (Vec::new(), Vec::new());
    for item in &m.cleanup {
        if let Some(copy) = item.strip_prefix(COPY) {
            let Some((market, plugin)) = copy.split_once('/') else {
                continue;
            };
            let dir = paths.copilot_installed_plugins().join(market).join(plugin);
            if !removed.is_some_and(|r| r.eq_ignore_ascii_case(market)) && !dir.is_dir() {
                copies.push(copy.to_string());
            }
            continue;
        }
        let has = |v: &Value| v.get("enabledPlugins").and_then(|e| e.get(item)).is_some();
        if !removed.is_some_and(|r| of_market(item, r)) && has(before) && !has(after) {
            entries.push(item.clone());
        }
    }
    let mut notes = Vec::new();
    if !copies.is_empty() {
        notes.push(pp::cleared_directory(&git_plan::names(&copies)));
    }
    if !entries.is_empty() {
        let p = shown(paths, &paths.copilot_settings());
        notes.push(pp::cleared_enabled(&p, &git_plan::names(&entries)));
    }
    (entries, notes)
}

/// `settings` without the marketplaces `names` and the `enabledPlugins` keys
/// `keys`, and without either object once it is empty.
fn without(settings: &Value, names: &[&str], keys: &[String]) -> Value {
    let mut v = settings.clone();
    let Some(top) = v.as_object_mut() else {
        return v;
    };
    let mut drop = |field: &str, gone: &dyn Fn(&str) -> bool| {
        let Some(o) = top.get_mut(field).and_then(Value::as_object_mut) else {
            return;
        };
        o.retain(|k, _| !gone(k));
        if o.is_empty() {
            // The other keys keep their order (it is not compared anyway).
            top.retain(|k, _| k != field);
        }
    };
    drop("extraKnownMarketplaces", &|k| names.contains(&k));
    drop("enabledPlugins", &|k| keys.iter().any(|g| g == k));
    v
}

// ---- sources ------------------------------------------------------------------------------

fn same_url(a: &str, b: &str) -> bool {
    let plain = |u: &str| {
        let u = u.trim().trim_end_matches('/');
        u.strip_suffix(".git").unwrap_or(u).to_string()
    };
    plain(a) == plain(b)
}

fn same_repo(url: &str, repo: &str) -> bool {
    github_repo_of(url).is_some_and(|r| r.eq_ignore_ascii_case(repo))
}

fn same_folder(a: &str, b: &str) -> bool {
    crate::update::names::same(Path::new(a), Path::new(b))
}

/// Whether an `extraKnownMarketplaces` entry records `spec`.
fn records(entry: &Value, spec: &SourceSpec) -> bool {
    use MarketSourceKind as K;
    let Some(source) = entry.get("source") else {
        return false;
    };
    let field = |k: &str| source.get(k).and_then(Value::as_str);
    let arg = spec.arg();
    let same = match (spec.kind(), field("source").unwrap_or_default()) {
        (K::Github, "github") => field("repo").is_some_and(|r| r.eq_ignore_ascii_case(arg)),
        (K::Github, "git" | "url") => field("url").is_some_and(|u| same_repo(u, arg)),
        (K::Git | K::Url, "git" | "url") => field("url").is_some_and(|u| same_url(u, arg)),
        (K::Git | K::Url, "github") => field("repo").is_some_and(|r| same_repo(arg, r)),
        (K::Directory, "directory" | "local") => field("path").is_some_and(|p| same_folder(p, arg)),
        _ => false,
    };
    same && spec.git_ref().is_none_or(|r| field("ref") == Some(r))
}

/// Whether a source as Copilot's list shows it is `spec`. What follows a `#`
/// is a ref and is not compared (no accepted source has a `#` of its own).
fn lists(shown: &str, spec: &SourceSpec) -> bool {
    use MarketSourceKind as K;
    let shown = shown.split('#').next().unwrap_or_default().trim();
    let arg = spec.arg();
    if let Some(repo) = shown.strip_prefix("GitHub: ") {
        return match spec.kind() {
            K::Github => repo.eq_ignore_ascii_case(arg),
            K::Git | K::Url => same_repo(arg, repo),
            _ => false,
        };
    }
    if let Some(url) = shown.strip_prefix("URL: ") {
        return match spec.kind() {
            K::Github => same_repo(url, arg),
            K::Git | K::Url => same_url(url, arg),
            _ => false,
        };
    }
    shown
        .strip_prefix("Local: ")
        .is_some_and(|p| spec.kind() == K::Directory && same_folder(p, arg))
}

// ---- Copilot's answers ----------------------------------------------------------------------

/// The array an answer is: the whole output, or what starts on a line of its
/// own after a notice. `None` for anything else, a cut output too.
fn json_array(out: &RunOutput) -> Option<Vec<Value>> {
    if out.truncated {
        return None;
    }
    let text = out.stdout.trim_start_matches('\u{feff}').trim();
    let parse = |s: &str| match serde_json::from_str(s) {
        Ok(Value::Array(a)) => Some(a),
        _ => None,
    };
    parse(text).or_else(|| text.find("\n[").and_then(|at| parse(&text[at + 1..])))
}

/// One marketplace of the list, as printed (not masked).
struct Entry {
    name: String,
    source: String,
    is_default: bool,
}

/// `[{"name", "source", "isDefault"}]`.
fn entries(out: &RunOutput) -> Option<Vec<Entry>> {
    let array = json_array(out)?;
    if array.len() > MAX_ENTRIES {
        return None;
    }
    array
        .iter()
        .map(|e| {
            let name = e.get("name")?.as_str().filter(|n| !n.is_empty())?;
            let source = e.get("source").and_then(Value::as_str);
            Some(Entry {
                name: name.to_string(),
                source: source.unwrap_or_default().to_string(),
                is_default: e.get("isDefault").and_then(Value::as_bool) == Some(true),
            })
        })
        .collect()
}

/// A source of the list as it may be shown and kept: an address masked, a
/// folder in the `~` form with user folder names hidden. The prefix stays.
fn masked_source(paths: &Paths, source: &str) -> String {
    let masked = if let Some(url) = source.strip_prefix("URL: ") {
        format!("URL: {}", mask_url(url))
    } else if let Some(path) = source.strip_prefix("Local: ") {
        let path = Display::new(paths.home()).path(Path::new(path));
        format!("Local: {}", mask_user_dirs(&path))
    } else {
        mask_user_dirs(&mask_urls_in(source))
    };
    line(&masked, MAX_SOURCE)
}

fn listed(paths: &Paths, entries: &[Entry]) -> Vec<CopilotListed> {
    entries
        .iter()
        .map(|e| CopilotListed {
            name: line(&e.name, MAX_NAME),
            source: masked_source(paths, &e.source),
            is_default: e.is_default,
        })
        .collect()
}

/// The plugins Copilot counts as installed from `market`: the entries of
/// `plugin list --json` of that marketplace that are `installed`, or `live`
/// and enabled (lower-case names).
fn counted(out: &RunOutput, market: &str) -> Option<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for e in json_array(out)? {
        let field = |k: &str| e.get(k).and_then(Value::as_str);
        let name = field("name")?;
        let used = match field("source") {
            Some("installed") => true,
            Some("live") => e.get("enabled").and_then(Value::as_bool) == Some(true),
            _ => false,
        };
        if used && field("marketplace").is_some_and(|m| m.eq_ignore_ascii_case(market)) {
            names.insert(name.to_lowercase());
        }
    }
    Some(names)
}

/// The plugins Copilot named when it refused a removal without `--force`
/// (only names of the `[A-Za-z0-9._-]` form); empty when `output` is not
/// that refusal.
pub fn plugins_in_refusal(output: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(list) = output
        .lines()
        .find_map(|l| l.split_once(REFUSAL).map(|(_, rest)| rest))
    else {
        return out;
    };
    for item in list.split(',') {
        let item = item.trim().trim_end_matches('.');
        let name = item.split('@').next().unwrap_or_default();
        let ok = !name.is_empty()
            && name.len() <= MAX_NAME
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
        if ok && out.len() < MAX_REFUSED && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    out
}

// ---- planning ---------------------------------------------------------------------------------

/// What the files say a removal of `market` takes along or switches off: the
/// copies under `installed-plugins/<market>/` and the `enabledPlugins` keys
/// of that marketplace. A plugin counts as installed with a copy, or switched
/// on from a directory marketplace (it runs in place).
fn dependents(paths: &Paths, settings: &Value, market: &str) -> Vec<Dependent> {
    let directory = markets(settings)
        .filter(|(n, _)| n.eq_ignore_ascii_case(market))
        .any(|(_, e)| e.get("source").is_some_and(is_copilot_directory_source));
    // Lower-case plugin name -> (name as shown, switch, copy).
    let mut found: BTreeMap<String, (String, Option<bool>, bool)> = BTreeMap::new();
    let root = paths.copilot_installed_plugins();
    for m in folders(&root) {
        if m.starts_with(['_', '.']) || !m.eq_ignore_ascii_case(market) {
            continue;
        }
        for p in folders(&root.join(&m)) {
            found.insert(p.to_lowercase(), (p, None, true));
        }
    }
    for (key, on) in enabled(settings) {
        let Some((name, m)) = split_key(key) else {
            continue;
        };
        if m.eq_ignore_ascii_case(market) {
            let e = found
                .entry(name.to_lowercase())
                .or_insert_with(|| (name.to_string(), None, false));
            e.1 = on.as_bool();
        }
    }
    found
        .into_values()
        .map(|(name, on, copy)| Dependent {
            key: format!("{name}@{market}"),
            scope: Some(Scope::User),
            project: None,
            enabled: on,
            installed: copy || (directory && on == Some(true)),
        })
        .collect()
}

/// The folder `installed-plugins/<market>` as it is named on disk.
fn installed_dir(paths: &Paths, market: &str) -> Option<PathBuf> {
    let root = paths.copilot_installed_plugins();
    folders(&root)
        .into_iter()
        .find(|m| m.eq_ignore_ascii_case(market))
        .map(|m| root.join(m))
}

/// SHA-256 of what a removal is planned on.
fn fingerprint(settings: &Value, row: &Marketplace, dependents: &[Dependent]) -> String {
    let mut hash = Sha256::new();
    let mut put = |s: &str| {
        hash.update((s.len() as u64).to_le_bytes());
        hash.update(s.as_bytes());
    };
    put(&row.facts.key);
    put(if row.layer == MarketplaceLayer::CliOnly {
        "cliOnly"
    } else {
        "user"
    });
    let entry = settings
        .get("extraKnownMarketplaces")
        .and_then(|m| m.get(&row.facts.key));
    put(&entry.map(Value::to_string).unwrap_or_default());
    for d in dependents {
        put(&d.key);
        put(&format!("{:?} {}", d.enabled, d.installed));
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Copilot's rows from the files, with `held` laid over them.
fn rows(paths: &Paths, fs: &SafeFs, held: Option<&[CopilotListed]>) -> Vec<Marketplace> {
    let rows = catalogs::read(paths, fs, HarnessId::Copilot).into_rows();
    match held {
        Some(list) => catalogs::overlay_copilot(rows, list, &CopilotGuard::read(paths, fs)),
        None => rows,
    }
}

/// One command of a plan, as the confirmation shows it.
fn command(
    paths: &Paths,
    args: &[&str],
    timeout: Duration,
    expect: MarketExpect,
) -> Result<CliCommand, WriteError> {
    let spec =
        crate::cli::resolve_in(PROGRAM, &paths.cli_search()).map_err(|e| WriteError::CliStart {
            code: RunError::Resolve(e.clone()).code(),
            reason: e.text(paths),
        })?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    let run_dir = paths.run_dir();
    Ok(CliCommand {
        harness: Some(HarnessId::Copilot),
        program: PROGRAM.to_string(),
        args: args.iter().map(|a| a.to_string()).collect(),
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: String::new(),
        expect: Expect::Market(Box::new(expect)),
        cwd_shown: Some(shown(paths, &run_dir)),
        cwd: Some(run_dir),
        timeout: Some(timeout),
    })
}

fn net(host: &str, what: Text, by: &str) -> MarketNetwork {
    MarketNetwork {
        host: host.to_string(),
        what,
        by: by.to_string(),
    }
}

/// What every plan of Copilot shares: the expectation of its operation with
/// nothing named yet, and the confirmation.
fn base(
    paths: &Paths,
    action: MarketAction,
    settings: &Settings,
    held: Option<&[CopilotListed]>,
) -> (MarketExpect, MarketPlanInfo) {
    let file = paths.copilot_settings();
    let clearable = Clearable::find(paths, &settings.value, held.unwrap_or_default());
    let expect = MarketExpect {
        harness: HarnessId::Copilot,
        action,
        role: MarketRole::Run,
        name: None,
        source: None,
        force: false,
        fingerprint: String::new(),
        dependents: Vec::new(),
        gone: Vec::new(),
        watched: vec![file.clone()],
        cleanup: clearable.expected(),
        listed: Vec::new(),
    };
    // A list rewrites nothing of its own.
    let comments_lost = if settings.comments && action != MarketAction::List {
        vec![file]
    } else {
        Vec::new()
    };
    let info = MarketPlanInfo {
        harness: HarnessId::Copilot,
        action,
        name: None,
        force: false,
        source: None,
        source_read: None,
        writes: Vec::new(),
        plugins: Vec::new(),
        plugins_fate: None,
        other_projects: None,
        // What any command of Copilot may connect to.
        network: vec![
            net("github.com", words::plan::net_copilot_gh(), "gh"),
            net("api.github.com", words::plan::net_copilot_api(), PROGRAM),
        ],
        cautions: Vec::new(),
        cleanup: clearable.folders(paths),
        cleanup_entries: clearable.entries.clone(),
        comments_lost,
        no_readd: None,
    };
    (expect, info)
}

fn write_of(path: PathBuf, what: Text, change: WriteChange) -> PredictedWrite {
    PredictedWrite { path, what, change }
}

fn config_write(paths: &Paths) -> PredictedWrite {
    write_of(
        paths.copilot_config(),
        words::plan::copilot_config(),
        WriteChange::Edit,
    )
}

/// The plan: commands only, `settings.json` copied for the record.
fn assemble(
    paths: &Paths,
    subject: MarketSubject,
    commands: Vec<CliCommand>,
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
    .with_commands(commands)
    .with_kept(vec![paths.copilot_settings()])
    .with_market(info)
}

fn subject(action: MarketAction, name: Option<String>) -> MarketSubject {
    MarketSubject {
        harness: HarnessId::Copilot,
        action,
        name,
        source_kind: None,
        source_shown: String::new(),
        readd: None,
        force: false,
        removed: Vec::new(),
    }
}

/// A plan for `req` (see [`super::plan`]); `held` is the list Copilot
/// answered in the last 10 minutes. Reads files only. An addition's input is
/// checked before anything else, so that a source that carries a token is
/// refused in the add form whatever else keeps the plan from being made.
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
    held: Option<&[CopilotListed]>,
) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    let spec = match req {
        MarketPlanRequest::Add {
            source, git_ref, ..
        } => Some(source::parse(
            paths,
            &fs,
            HarnessId::Copilot,
            source,
            git_ref.as_deref(),
        )?),
        _ => None,
    };
    let moved = match scan.cli.copilot {
        CliState::Moved(var) => Some(var),
        CliState::Ready | CliState::Missing => paths.cli_moved(PROGRAM),
    };
    if let Some(var) = moved {
        return Err(WriteError::CliStart {
            code: "cli_unsupported",
            reason: words::cli_moved(var, PROGRAM),
        });
    }
    if scan.cli.copilot == CliState::Missing {
        return Err(WriteError::CliStart {
            code: "cli_not_found",
            reason: words::reason::cli_missing(PROGRAM),
        });
    }
    let settings = read_settings(paths, &fs)?;
    if let Some(spec) = spec {
        return plan_add(paths, &fs, &settings, held, spec);
    }
    match req {
        MarketPlanRequest::Add { .. } => Err(not_ours()),
        MarketPlanRequest::Remove { marketplace_id, .. } => {
            let cli = scan.cli.copilot;
            plan_remove(paths, &fs, &settings, held, cli, marketplace_id)
        }
        MarketPlanRequest::List { .. } => plan_list(paths, &settings, held),
    }
}

fn plan_add(
    paths: &Paths,
    fs: &SafeFs,
    settings: &Settings,
    held: Option<&[CopilotListed]>,
    spec: SourceSpec,
) -> Result<Plan, WriteError> {
    // The names registered as far as acm can know.
    let mut existing: Vec<String> = markets(&settings.value)
        .map(|(n, _)| n.clone())
        .chain(held.unwrap_or_default().iter().map(|l| l.name.clone()))
        .chain([COPILOT_DEFAULT.0.to_string()])
        .collect();
    if let Some(name) = spec.name() {
        source::check_unregistered(name, existing.iter().map(String::as_str))?;
    }
    // And every row's name: an addition is offered for undoing only when
    // there was none of its name (P1-5).
    for row in rows(paths, fs, held) {
        if !has_name(&existing, &row.name) {
            existing.push(row.name);
        }
    }

    let (mut expect, mut info) = base(paths, MarketAction::Add, settings, held);
    expect.name = spec.name().map(str::to_string);
    expect.source = Some(spec.clone());
    expect.listed = existing;

    info.name = expect.name.clone();
    info.source = Some(MarketplaceSource {
        kind: spec.kind(),
        shown: spec.shown().to_string(),
        git_ref: spec.git_ref().map(str::to_string),
        sub: None,
    });
    let change = if settings.exists {
        WriteChange::Edit
    } else {
        WriteChange::Create
    };
    info.writes.push(write_of(
        paths.copilot_settings(),
        words::plan::copilot_settings_added(spec.name()),
        change,
    ));
    if spec.kind() != MarketSourceKind::Directory {
        info.writes.push(write_of(
            paths.copilot_marketplaces(),
            words::plan::copilot_clone(),
            WriteChange::Create,
        ));
        let host = match spec.kind() {
            MarketSourceKind::Github => Some("github.com".to_string()),
            _ => url::Url::parse(spec.arg())
                .ok()
                .and_then(|u| u.host_str().map(str::to_string)),
        };
        let host = host.unwrap_or_else(|| spec.shown().to_string());
        info.network
            .insert(1, net(&host, words::plan::net_copilot_clone(), "git"));
        info.cautions.push(words::plan::copilot_private_unknown());
    }
    info.writes.push(config_write(paths));

    let mut s = subject(MarketAction::Add, expect.name.clone());
    s.source_kind = Some(spec.kind());
    s.source_shown = spec.shown().to_string();

    let arg = spec.arg_with_ref();
    let mut check = expect.clone();
    check.role = MarketRole::Check;
    let commands = vec![
        command(paths, &[ADD[0], ADD[1], ADD[2], &arg], ADD_TIMEOUT, expect)?,
        command(paths, &LIST, LIST_TIMEOUT, check)?,
    ];
    Ok(assemble(paths, s, commands, info))
}

fn plan_remove(
    paths: &Paths,
    fs: &SafeFs,
    settings: &Settings,
    held: Option<&[CopilotListed]>,
    cli: CliState,
    id: &str,
) -> Result<Plan, WriteError> {
    let mut all = rows(paths, fs, held);
    catalogs::apply_cli_state(all.iter_mut(), HarnessId::Copilot, cli);
    let refused = |code: MarketCode, reason: Text| WriteError::Refused {
        code: code.as_str(),
        reason,
        paths: Vec::new(),
    };
    let Some(row) = all.into_iter().find(|r| r.id == id) else {
        return Err(refused(MarketCode::NotFound, words::reason::not_found()));
    };
    if !row.removable {
        let why = row.reason.clone().unwrap_or_else(words::reason::not_found);
        return Err(refused(MarketCode::NotRemovable, why));
    }
    let name = row.facts.key.clone();
    if !source::name_ok(HarnessId::Copilot, &name) {
        let why = words::row::name_not_passable();
        return Err(refused(MarketCode::NotRemovable, why));
    }
    let cli_only = row.layer == MarketplaceLayer::CliOnly;
    let found = dependents(paths, &settings.value, &name);
    let force = found.iter().any(|d| d.installed);
    // A row only the list has: from a list asked for, and never with
    // `--force` (P1-2).
    let list: &[CopilotListed] = match held {
        _ if !cli_only => &[],
        Some(list) if !force && !list.is_empty() => list,
        _ => {
            let why = if force {
                words::reason::cli_only_has_plugins()
            } else {
                words::reason::cli_only_not_asked()
            };
            return Err(refused(MarketCode::NotRemovable, why));
        }
    };

    let (mut expect, mut info) = base(paths, MarketAction::Remove, settings, held);
    let readd = row.facts.readd.clone();
    expect.name = Some(name.clone());
    expect.source = readd.as_ref().and_then(|r| {
        source::parse_recorded(paths, fs, HarnessId::Copilot, r.source(), r.git_ref()).ok()
    });
    expect.force = force;
    expect.fingerprint = fingerprint(&settings.value, &row, &found);
    expect.dependents = found.clone();
    expect.gone = row.facts.gone.clone();
    if force
        && let Some(dir) = installed_dir(paths, &name)
        && !expect.gone.contains(&dir)
    {
        expect.gone.push(dir);
    }
    expect.listed = list.iter().map(|l| l.name.clone()).collect();

    info.name = Some(name.clone());
    info.force = force;
    info.source = Some(row.source.clone());
    info.plugins_fate = (!found.is_empty()).then_some(PluginsFate::Uninstalled);
    info.plugins = found.clone();
    // The entries the removal takes itself are among its plugins.
    info.cleanup_entries.retain(|k| !of_market(k, &name));
    if expect.source.is_none() {
        // A row only Copilot's list has is in no file acm copies.
        let file = (!cli_only).then(|| shown(paths, &paths.copilot_settings()));
        info.no_readd = Some(words::plan::cannot_add_back(file.as_deref()));
    }
    if !cli_only {
        let what = if found.is_empty() {
            words::plan::copilot_settings_removed(&name)
        } else {
            words::plan::copilot_settings_forced(&name)
        };
        info.writes
            .push(write_of(paths.copilot_settings(), what, WriteChange::Edit));
    }
    let installed = paths.copilot_installed_plugins();
    for p in &expect.gone {
        let what = if crate::update::names::contains(&installed, p) {
            words::plan::copilot_plugins_removed(&name)
        } else {
            words::plan::copy_removed()
        };
        info.writes
            .push(write_of(p.clone(), what, WriteChange::Delete));
    }
    info.writes.push(config_write(paths));
    if force {
        info.cautions.push(words::plan::copilot_force_config());
    }
    if row.source.kind == MarketSourceKind::Directory {
        info.cautions
            .push(words::plan::source_folder_stays(&row.source.shown));
    }

    let mut s = subject(MarketAction::Remove, Some(name.clone()));
    s.source_kind = Some(row.source.kind);
    s.source_shown = row.source.shown.clone();
    // Only a source that passed the input check (stage M's decision P2-2).
    s.readd = expect
        .source
        .as_ref()
        .map(|spec| Readd::of(HarnessId::Copilot, spec));
    s.force = force;
    s.removed = found
        .iter()
        .filter(|d| d.installed)
        .map(|d| d.key.clone())
        .collect();

    let mut check = expect.clone();
    check.role = MarketRole::Check;
    let mut args = REMOVE.to_vec();
    if force {
        args.push("--force");
    }
    args.push(&name);
    let run = command(paths, &args, REMOVE_TIMEOUT, expect)?;
    let commands = if force {
        vec![command(paths, &PLUGIN_LIST, LIST_TIMEOUT, check)?, run]
    } else if cli_only {
        vec![run, command(paths, &LIST, LIST_TIMEOUT, check)?]
    } else {
        vec![run]
    };
    Ok(assemble(paths, s, commands, info))
}

fn plan_list(
    paths: &Paths,
    settings: &Settings,
    held: Option<&[CopilotListed]>,
) -> Result<Plan, WriteError> {
    let (expect, mut info) = base(paths, MarketAction::List, settings, held);
    info.writes.push(config_write(paths));
    let commands = vec![command(paths, &LIST, LIST_TIMEOUT, expect)?];
    let s = subject(MarketAction::List, None);
    Ok(assemble(paths, s, commands, info))
}

// ---- right before the commands ------------------------------------------------------------

/// Copilot's own checks right before the command: nothing it may clear is
/// there that the confirmation did not name; a folder to add is still what
/// was read and not registered; a row to remove is as planned.
pub fn precheck(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    before: &MarketBefore,
) -> Result<(), WriteError> {
    let _ = cmd;
    if m.action == MarketAction::List {
        // Never the answer of an earlier run.
        take_answer(paths);
    }
    let file = paths.copilot_settings();
    let fs = SafeFs::new(paths);
    let settings = match before.file(&file) {
        Some(snap) => value_of(snap).ok_or_else(|| unreadable(paths))?,
        None => read_settings(paths, &fs)?.value,
    };
    let now = Clearable::find(paths, &settings, &[]).expected();
    if now.iter().any(|item| !m.cleanup.contains(item)) {
        return Err(WriteError::Stale(shown(paths, &file)));
    }
    if m.role != MarketRole::Run {
        return Ok(());
    }
    match m.action {
        MarketAction::Add => precheck_add(paths, &fs, m, &settings),
        // A command acm did not plan has no fingerprint of a row; the check
        // of its arguments refuses it.
        MarketAction::Remove if !m.fingerprint.is_empty() => {
            precheck_remove(paths, &fs, m, &settings)
        }
        _ => Ok(()),
    }
}

fn precheck_add(
    paths: &Paths,
    fs: &SafeFs,
    m: &MarketExpect,
    settings: &Value,
) -> Result<(), WriteError> {
    let Some(spec) = &m.source else {
        return Ok(());
    };
    if spec.kind() != MarketSourceKind::Directory {
        return Ok(());
    }
    let again = source::parse(paths, fs, HarnessId::Copilot, spec.arg(), None);
    if again.ok().as_ref() != Some(spec) {
        return Err(WriteError::Stale(shown(paths, Path::new(spec.arg()))));
    }
    let registered = spec
        .name()
        .is_some_and(|n| markets(settings).any(|(k, _)| k.eq_ignore_ascii_case(n)));
    if registered {
        return Err(WriteError::Stale(shown(paths, &paths.copilot_settings())));
    }
    Ok(())
}

fn precheck_remove(
    paths: &Paths,
    fs: &SafeFs,
    m: &MarketExpect,
    settings: &Value,
) -> Result<(), WriteError> {
    // The list as the plan copied it, however old it is by now (P1-2).
    let list: Vec<CopilotListed> = m
        .listed
        .iter()
        .map(|n| CopilotListed {
            name: n.clone(),
            source: String::new(),
            is_default: n == COPILOT_DEFAULT.0,
        })
        .collect();
    let cli_only = !list.is_empty();
    let layer = if cli_only {
        MarketplaceLayer::CliOnly
    } else {
        MarketplaceLayer::User
    };
    let name = m.name.as_deref().unwrap_or_default();
    let found = dependents(paths, settings, name);
    let row = rows(paths, fs, cli_only.then_some(list.as_slice()))
        .into_iter()
        .find(|r| r.facts.key == name && r.layer == layer && r.removable);
    let same = row.is_some_and(|r| {
        found == m.dependents && fingerprint(settings, &r, &found) == m.fingerprint
    });
    if !same {
        return Err(WriteError::Stale(shown(paths, &paths.copilot_settings())));
    }
    Ok(())
}

// ---- after the commands -------------------------------------------------------------------------

/// Which of acm's commands `cmd` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    Add,
    AddCheck,
    Remove,
    /// `plugin list --json` before a removal with `--force`.
    ForceCheck,
    /// The list after removing a row only the list had.
    RemoveCheck,
    List,
}

/// `None` for a command whose arguments are not acm's for what it expects.
fn task(cmd: &CliCommand, m: &MarketExpect) -> Option<Task> {
    use MarketAction as A;
    use MarketRole as R;
    let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
    let is = |want: &[&str]| args == want;
    match (m.action, m.role) {
        (A::Add, R::Run) => {
            let arg = m.source.as_ref()?.arg_with_ref();
            is(&[ADD[0], ADD[1], ADD[2], &arg]).then_some(Task::Add)
        }
        (A::Add, R::Check) => (m.source.is_some() && is(&LIST)).then_some(Task::AddCheck),
        (A::Remove, R::Run) => {
            let name = m.name.as_deref()?;
            let mut want = REMOVE.to_vec();
            if m.force {
                want.push("--force");
            }
            want.push(name);
            is(&want).then_some(Task::Remove)
        }
        (A::Remove, R::Check) => {
            m.name.as_ref()?;
            if m.force {
                is(&PLUGIN_LIST).then_some(Task::ForceCheck)
            } else {
                is(&LIST).then_some(Task::RemoveCheck)
            }
        }
        (A::List, R::Run) => is(&LIST).then_some(Task::List),
        (A::List, R::Check) => None,
    }
}

fn failed(code: &'static str, reason: Text) -> WriteError {
    WriteError::Cli {
        code,
        reason,
        output: None,
        dir: String::new(),
    }
}

fn unexpected(reason: Text) -> WriteError {
    failed("cli_unexpected", reason)
}

fn not_ours() -> WriteError {
    WriteError::Unsupported(words::not_a_market_command())
}

/// Why the command ended otherwise than with 0.
fn ended(out: &RunOutput) -> Option<Text> {
    match out.code {
        Some(0) => None,
        Some(code) => Some(pp::exit_code(PROGRAM, code)),
        None => Some(pp::exit_none(PROGRAM)),
    }
}

fn exit_ok(out: &RunOutput) -> Result<(), WriteError> {
    ended(out).map_or(Ok(()), |why| Err(failed("cli_failed", why)))
}

/// The settings before the plan's commands and after one of them, with what
/// Copilot cleared of the announced entries.
struct Compared<'a> {
    paths: &'a Paths,
    before: Value,
    after: Value,
    cleared: Vec<String>,
}

impl Compared<'_> {
    fn file(&self) -> String {
        shown(self.paths, &self.paths.copilot_settings())
    }

    /// The names of the entries of `extraKnownMarketplaces` that are new.
    fn new_markets(&self) -> Vec<&str> {
        markets(&self.after)
            .filter(|(n, _)| !markets(&self.before).any(|(old, _)| old == *n))
            .map(|(n, _)| n.as_str())
            .collect()
    }

    /// The `enabledPlugins` keys of the marketplace `name` there were.
    fn keys_of(&self, name: &str) -> Vec<String> {
        enabled(&self.before)
            .map(|(k, _)| k)
            .filter(|k| of_market(k, name))
            .cloned()
            .collect()
    }

    /// Fails when `settings.json` changed in more than the marketplaces
    /// `names`, the `enabledPlugins` keys `keys` and what was cleared.
    fn only(&self, names: &[&str], keys: &[String]) -> Result<(), WriteError> {
        let mut keys = keys.to_vec();
        keys.extend(self.cleared.iter().cloned());
        if without(&self.before, names, &keys) == without(&self.after, names, &keys) {
            return Ok(());
        }
        Err(unexpected(words::fail::other_values_changed(&self.file())))
    }
}

fn outcome(kind: OutcomeKind, name: &str) -> Outcome {
    Outcome {
        kind,
        from: None,
        to: None,
        name: Some(name.to_string()),
        marketplace_id: None,
        readd: None,
    }
}

fn done(o: Outcome) -> Verified {
    Verified {
        notes: Vec::new(),
        outcome: Some(o),
        checks_not_needed: false,
    }
}

fn verify_add(
    c: &Compared,
    m: &MarketExpect,
    spec: &SourceSpec,
    out: &RunOutput,
) -> Result<Verified, WriteError> {
    if let Some(mut why) = ended(out) {
        if spec.kind() != MarketSourceKind::Directory {
            why = Text::sentences([&why, &words::fail::sign_in_hint()]);
        }
        return Err(failed("cli_failed", why));
    }
    let names = c.new_markets();
    c.only(&names, &[])?;
    let new: Vec<(&String, &Value)> = markets(&c.after)
        .filter(|(n, _)| names.contains(&n.as_str()))
        .collect();

    let mut v = Verified::default();
    let chosen: &str = match new.as_slice() {
        [] => {
            // Nothing new: an entry that was there already, or Copilot
            // recorded it elsewhere (the check after this decides).
            v.outcome = markets(&c.before)
                .find(|(_, e)| records(e, spec))
                .map(|(name, _)| outcome(OutcomeKind::AlreadyAdded, name));
            v.checks_not_needed = v.outcome.is_some();
            return Ok(v);
        }
        [(name, entry)] => {
            if !records(entry, spec) {
                return Err(unexpected(words::fail::source_differs(&c.file(), name)));
            }
            name
        }
        _ => {
            // Several (a one-time migration, say): the one of the source
            // asked for; the others are a caution (P2-15).
            let matching: Vec<&str> = new
                .iter()
                .filter(|(_, e)| records(e, spec))
                .map(|(n, _)| n.as_str())
                .collect();
            let &[name] = matching.as_slice() else {
                return Err(unexpected(words::fail::which_was_added(&c.file())));
            };
            let others: Vec<String> = names
                .iter()
                .filter(|n| **n != name)
                .map(|n| n.to_string())
                .collect();
            v.notes
                .push(words::result::other_entries_added(&c.file(), &others));
            name
        }
    };
    if let Some(want) = spec.name()
        && want != chosen
    {
        return Err(unexpected(words::fail::name_differs(want, chosen)));
    }
    let mut o = outcome(OutcomeKind::Added, chosen);
    // Offered for undoing only when there was no row of its name (P1-5).
    if !has_name(&m.listed, chosen) {
        o.marketplace_id = Some(catalogs::row_id(HarnessId::Copilot, chosen));
    }
    v.outcome = Some(o);
    v.checks_not_needed = true;
    Ok(v)
}

/// The check after an addition, run when `settings.json` got no entry: the
/// list decides (P1-4).
fn verify_add_check(
    c: &Compared,
    m: &MarketExpect,
    spec: &SourceSpec,
    out: &RunOutput,
) -> Result<Verified, WriteError> {
    c.only(&c.new_markets(), &[])?;
    // Written between the two commands: the file shows it after all.
    if markets(&c.after).any(|(_, e)| records(e, spec)) {
        return Ok(Verified::default());
    }
    exit_ok(out)?;
    let list = entries(out).ok_or_else(|| unexpected(words::fail::list_unreadable()))?;
    let found: Vec<&Entry> = list
        .iter()
        .filter(|e| {
            spec.name().is_some_and(|n| n.eq_ignore_ascii_case(&e.name)) || lists(&e.source, spec)
        })
        .collect();
    let new: Vec<&Entry> = found
        .iter()
        .copied()
        .filter(|e| !has_name(&m.listed, &e.name))
        .collect();
    let name = match (new.as_slice(), found.as_slice()) {
        (_, []) => return Err(failed("cli_failed", words::fail::not_added(PROGRAM))),
        ([one], _) | ([], [one]) => line(&one.name, MAX_NAME),
        _ => {
            let p = shown(c.paths, &c.paths.copilot_config());
            return Err(unexpected(words::fail::which_was_added(&p)));
        }
    };
    // No id: the files have no row of it to remove.
    let mut v = done(outcome(OutcomeKind::Added, &name));
    v.notes.push(words::result::copilot_recorded_in_config());
    Ok(v)
}

/// A removal that is done: its row's id and how to add it again.
fn removed(m: &MarketExpect, name: &str) -> Verified {
    let mut o = outcome(OutcomeKind::Removed, name);
    o.marketplace_id = Some(catalogs::row_id(HarnessId::Copilot, name));
    o.readd = m.source.as_ref().map(|s| Readd::of(HarnessId::Copilot, s));
    done(o)
}

fn verify_remove(
    c: &Compared,
    m: &MarketExpect,
    name: &str,
    out: &RunOutput,
) -> Result<Verified, WriteError> {
    if let Some(why) = ended(out) {
        let printed = format!("{}\n{}", out.stderr, out.stdout);
        if printed.contains(REFUSAL) {
            // acm does not add `--force` by itself (S12).
            let plugins = plugins_in_refusal(&printed);
            return Err(WriteError::HasPlugins {
                reason: words::fail::has_plugins(),
                refused: Box::new(PluginsRefusal {
                    plugins,
                    manual: words::manual::copilot_remove_force(name),
                }),
                output: None,
                dir: String::new(),
            });
        }
        return Err(failed("cli_failed", why));
    }
    let cli_only = !m.listed.is_empty();
    let still = || unexpected(words::fail::still_recorded(&c.file(), name));
    if !cli_only && markets(&c.after).any(|(n, _)| n == name) {
        return Err(still());
    }
    if m.force {
        if enabled(&c.after).any(|(k, _)| of_market(k, name)) {
            return Err(still());
        }
        if let Some(dir) = installed_dir(c.paths, name) {
            let p = shown(c.paths, &dir);
            return Err(unexpected(words::fail::copy_not_removed(&p)));
        }
    }
    let names: &[&str] = if cli_only { &[] } else { &[name] };
    c.only(names, &c.keys_of(name))?;

    // A row only the list had is checked against the list after this.
    let mut v = if cli_only {
        Verified::default()
    } else {
        removed(m, name)
    };
    for p in m.gone.iter().filter(|p| p.exists()) {
        v.notes.push(words::result::copy_left(&shown(c.paths, p)));
    }
    Ok(v)
}

/// Before a removal with `--force`: Copilot must count the plugins the
/// confirmation listed, else the removal is not run (P1-3).
fn verify_force_check(
    c: &Compared,
    m: &MarketExpect,
    name: &str,
    out: &RunOutput,
) -> Result<Verified, WriteError> {
    exit_ok(out)?;
    let theirs = counted(out, name).ok_or_else(|| unexpected(words::fail::list_unreadable()))?;
    let ours: BTreeSet<String> = m
        .dependents
        .iter()
        .filter(|d| d.installed)
        .filter_map(|d| split_key(&d.key))
        .map(|(n, _)| n.to_lowercase())
        .collect();
    if theirs != ours {
        return Err(WriteError::Refused {
            code: "stale",
            reason: words::fail::plugins_changed(),
            paths: Vec::new(),
        });
    }
    c.only(&[], &[])?;
    Ok(Verified::default())
}

fn verify_remove_check(
    c: &Compared,
    m: &MarketExpect,
    name: &str,
    out: &RunOutput,
) -> Result<Verified, WriteError> {
    exit_ok(out)?;
    let list = entries(out).ok_or_else(|| unexpected(words::fail::list_unreadable()))?;
    if list.iter().any(|e| e.name.eq_ignore_ascii_case(name)) {
        return Err(failed("cli_failed", words::fail::still_listed(name)));
    }
    c.only(&[], &c.keys_of(name))?;
    Ok(removed(m, name))
}

fn verify_list(c: &Compared, out: &RunOutput) -> Result<Vec<CopilotListed>, WriteError> {
    exit_ok(out)?;
    let list = entries(out).ok_or_else(|| unexpected(words::fail::list_unreadable()))?;
    c.only(&[], &[])?;
    Ok(listed(c.paths, &list))
}

/// A failure that says what was cleared too (a failure has no cautions).
fn with_cleared(e: WriteError, notes: &[Text]) -> WriteError {
    if notes.is_empty() {
        return e;
    }
    let join = |reason: &Text| Text::sentences(std::iter::once(reason).chain(notes));
    match e {
        WriteError::Cli {
            code,
            reason,
            output,
            dir,
        } => WriteError::Cli {
            code,
            reason: join(&reason),
            output,
            dir,
        },
        WriteError::Refused {
            code,
            reason,
            paths,
        } => WriteError::Refused {
            code,
            reason: join(&reason),
            paths,
        },
        WriteError::HasPlugins {
            reason,
            refused,
            output,
            dir,
        } => WriteError::HasPlugins {
            reason: join(&reason),
            refused,
            output,
            dir,
        },
        e => e,
    }
}

/// What the command left (see the module docs).
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let task = task(cmd, m).ok_or_else(not_ours)?;
    let file = paths.copilot_settings();
    let snap = before.file(&file).ok_or_else(not_ours)?;
    let b = value_of(snap).ok_or_else(|| unreadable(paths))?;
    let fs = SafeFs::new(paths);
    let after = engine::snap_of(paths, &fs, &file)
        .ok()
        .and_then(|s| value_of(&s));
    let Some(a) = after else {
        let why = common::invalid_json(&shown(paths, &file), "JSON");
        if task == Task::List {
            keep_answer(paths, Err(why.clone()));
        }
        return Err(unexpected(why));
    };
    // What a removal takes away itself is not the clean-up (from the removal
    // on: the check before it takes nothing).
    let removing = matches!(task, Task::Remove | Task::RemoveCheck)
        .then_some(m.name.as_deref())
        .flatten();
    let (cleared, mut notes) = cleared(paths, m, &b, &a, removing);
    let c = Compared {
        paths,
        before: b,
        after: a,
        cleared,
    };
    let name = m.name.as_deref().unwrap_or_default();
    let result = match (task, &m.source) {
        (Task::Add, Some(spec)) => verify_add(&c, m, spec, out),
        (Task::AddCheck, Some(spec)) => verify_add_check(&c, m, spec, out),
        (Task::Add | Task::AddCheck, None) => Err(not_ours()),
        (Task::Remove, _) => verify_remove(&c, m, name, out),
        (Task::ForceCheck, _) => verify_force_check(&c, m, name, out),
        (Task::RemoveCheck, _) => verify_remove_check(&c, m, name, out),
        (Task::List, _) => verify_list(&c, out).map(|list| {
            keep_answer(paths, Ok(list));
            done(Outcome {
                kind: OutcomeKind::Listed,
                from: None,
                to: None,
                name: None,
                marketplace_id: None,
                readd: None,
            })
        }),
    };
    match result {
        Ok(mut v) => {
            notes.append(&mut v.notes);
            v.notes = notes;
            Ok(v)
        }
        Err(e) => {
            let e = with_cleared(e, &notes);
            if task == Task::List
                && let WriteError::Cli { reason, .. } = &e
            {
                keep_answer(paths, Err(reason.clone()));
            }
            Err(e)
        }
    }
}

/// Why the command did not run to its end, and what a clone stopped partway
/// may leave (P2-20).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, m: &MarketExpect, e: &RunError) -> Text {
    let _ = cmd;
    let why = e.text(paths);
    if m.action == MarketAction::List {
        keep_answer(paths, Err(why.clone()));
    }
    let clones = m.action == MarketAction::Add
        && m.role == MarketRole::Run
        && m.source
            .as_ref()
            .is_some_and(|s| s.kind() != MarketSourceKind::Directory);
    if !(clones && matches!(e, RunError::Timeout(..))) {
        return why;
    }
    let dir = shown(paths, &paths.copilot_marketplaces());
    let sep = std::path::MAIN_SEPARATOR;
    let left = [
        format!("{dir}{sep}.copilot-clone-*"),
        format!("{dir}{sep}*.lock"),
    ];
    Text::sentences([&why, &words::fail::may_be_left(&left)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_found_outside_strings_only() {
        for yes in ["// a\n{}", "{ /* a */ }", "{\"a\": \"b\\\\\" } // c"] {
            assert!(has_comments(yes.as_bytes()), "{yes}");
        }
        for no in [
            "{}",
            "{\"u\": \"https://h/x\"}",
            "{\"a\": \"\\\"// not\", \"b\": \"/*\"}",
            "{\"a\": 1,}",
        ] {
            assert!(!has_comments(no.as_bytes()), "{no}");
        }
    }

    #[test]
    fn the_refusal_gives_names_only() {
        let out = "Cannot remove marketplace \"m\". Installed plugins from this marketplace: \
                   alpha, beta-2@m, bad name, x;y, alpha.\nUse --force to remove it.";
        assert_eq!(plugins_in_refusal(out), ["alpha", "beta-2"]);
        assert!(plugins_in_refusal("Failed to remove marketplace: nope").is_empty());
    }
}
