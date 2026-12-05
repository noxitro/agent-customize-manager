//! Plugins of Claude Code and Copilot (P5).
//!
//! A check ([`check`]) compares the installed version with the one the
//! harness's local copy of the marketplace offers, without the network and
//! without starting a CLI:
//!
//! - [`marketplace_copy`] finds the copy through the lookup the marketplace
//!   listing uses ([`crate::market::catalogs::locate`]): for Claude Code
//!   what its kind keeps (a clone, a downloaded `marketplace.json`, or the
//!   person's folder or file), for Copilot the newest copy of that name in
//!   its cache ([`copilot_copies`]);
//! - [`offered_version`] reads the version there. Only a plugin kept in a
//!   folder of the marketplace (a relative `source`) has one: for Claude
//!   Code the plugin's own `.claude-plugin/plugin.json` first, then the
//!   entry's `version` (as Claude Code computes it); for Copilot the
//!   plugin's `plugin.json` only.
//!
//! A different version is "outdated": acm says "a different version", not
//! "a newer one", since the copy may be behind the installed plugin as
//! well. The same version stays unchecked, because the copy itself may be
//! out of date. A plugin from anywhere else (GitHub, a URL, npm, ...) has
//! no version in the copy: its CLI finds out when it updates. The records
//! ([`super::state::PluginRecord`]) hold versions only; [`view`] makes the
//! sentences, and lays a record over the list only while the installed
//! version ([`fingerprint`]) is the one checked.
//!
//! A plan ([`plan`], stage 3) runs the official CLI's `plugin update`
//! ([`crate::write::engine::Expect::PluginUpdate`]) in the empty
//! `~/.acm/run`: `claude plugin update <name@mkt> --scope user --json` or
//! `copilot plugin update <name@mkt>`, never with `-y` or
//! `--accept-command`. The confirmation says what the CLI is expected to
//! rewrite, what the new version may bring (read from the plugin's folder
//! in the local copy, when it holds another version), where the CLI
//! connects, and for Copilot which copies and `enabledPlugins` entries of
//! plugins from a directory marketplace it may clear. Right before the
//! run, [`precheck`] finds the installed record as planned; afterwards
//! [`verify`] reads the CLI's answer (Claude Code: the JSON on the last
//! line of its output; Copilot: its exit code, the plugin's `plugin.json`
//! and, when it says it was at the latest version, the plugin's folder
//! compared with what it held before) and the files. Nothing is undone by
//! acm, and the backup only keeps copies of the files the CLI rewrites.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cli::RunOutput;
use crate::market::catalogs::{self, linked, through_link};
use crate::market::text::{line, opt_line};
use crate::market::{iso, mtime_secs};
use crate::model::{
    Asset, AssetsResponse, CliState, HarnessId, PluginFacts, Scope, UpdateCode, UpdateMethod,
    UpdateState,
};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize};
use crate::scan::util::{Display, iso8601, mask_user_dirs};
use crate::text::update::{git_plan, note, plugin_plan as pp, reason};
use crate::text::{Text, common};
use crate::write::engine::{CliCommand, Expect, Plan, PlanKind, WriteError};
use crate::write::subject::{Subject, UpdateSubject};

use super::names;
use super::state::{Basis, PluginRecord, Store};
use super::{
    CheckCtx, CheckPart, NetworkUse, OutcomeKind, UndoScope, UpdateError, UpdateOutcome,
    UpdatePlanInfo, Verified,
};

/// What [`precheck`] found right before a CLI's update, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginBefore {
    /// Claude Code: the whole `installed_plugins.json`.
    installed: Option<Value>,
    /// `enabledPlugins` of the settings file (`None`: no file or no key).
    enabled: Option<Value>,
    /// The installed version.
    version: Option<String>,
    /// Copilot: every copy under `installed-plugins` (`<market>/<plugin>`,
    /// as the folders are named).
    copies: BTreeSet<String>,
    /// Copilot: the directory marketplaces of its `settings.json`.
    directory_markets: Vec<String>,
    /// Copilot: what the plugin's folder holds ([`folder_contents`]):
    /// `None` when acm could not read all of it. Its CLI may replace the
    /// files and keep the version (measured), so the check after the run
    /// compares them.
    contents: Option<BTreeMap<String, String>>,
}

/// Limits of [`folder_contents`]: files and folders met, bytes read, and
/// how deep it goes.
#[derive(Debug, Clone, Copy)]
struct FolderLimits {
    entries: usize,
    bytes: u64,
    depth: usize,
}

const FOLDER_LIMITS: FolderLimits = FolderLimits {
    entries: 4000,
    bytes: 64 * 1024 * 1024,
    depth: 16,
};

/// What a plugin's folder `dir` holds: each path from `dir` (with `/`) and
/// the SHA-256 of a file (`dir` for a folder, `link` for a link, which is
/// not followed). `None` when it holds more than `limits` allow, or a file
/// acm does not read (a `.env`, a credential file) or cannot read.
fn folder_contents(
    fs: &SafeFs,
    dir: &Path,
    limits: FolderLimits,
) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let mut todo: Vec<(PathBuf, String, usize)> = vec![(dir.to_path_buf(), String::new(), 1)];
    let mut bytes = 0u64;
    while let Some((d, prefix, depth)) = todo.pop() {
        for e in std::fs::read_dir(&d).ok()? {
            let e = e.ok()?;
            if out.len() >= limits.entries {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let ft = e.file_type().ok()?;
            if ft.is_symlink() {
                out.insert(rel, "link".into());
            } else if ft.is_dir() {
                if depth >= limits.depth {
                    return None;
                }
                out.insert(rel.clone(), "dir".into());
                todo.push((e.path(), rel, depth + 1));
            } else {
                let left = limits.bytes.checked_sub(bytes)?;
                let b = fs.read_all(&e.path(), left).ok()?;
                bytes += b.len() as u64;
                out.insert(rel, sha256(&b));
            }
        }
    }
    Some(out)
}

/// The paths that differ between two [`folder_contents`]: added, changed
/// or gone, in order.
fn contents_changed(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for (k, v) in after {
        if before.get(k) != Some(v) {
            out.insert(k.clone());
        }
    }
    out.extend(before.keys().filter(|k| !after.contains_key(*k)).cloned());
    out.into_iter().collect()
}

/// The time limit of a CLI's update: it may install the plugin's
/// dependencies (up to a minute, as Claude Code documents) after fetching.
pub const UPDATE_TIMEOUT: Duration = Duration::from_secs(300);

/// Characters of a name from a plugin's files kept.
const MAX_NAME: usize = 80;

/// Largest marketplace file or plugin manifest read.
const MAX_LOCAL_BYTES: u64 = 16 * 1024 * 1024;

/// Longest version string kept.
const MAX_VERSION: usize = 80;

/// Where a Copilot marketplace keeps its `marketplace.json`, in the order
/// of Copilot's plugin reference.
pub const COPILOT_FILES: [&str; 4] = [
    "marketplace.json",
    ".plugin/marketplace.json",
    ".github/plugin/marketplace.json",
    ".claude-plugin/marketplace.json",
];

/// Reads a local JSON file: `Ok(None)` when it is missing; the error names
/// the file.
pub type ReadJson<'a> = dyn Fn(&Path) -> Result<Option<Value>, Text> + 'a;

/// A local JSON file through `fs` (see [`ReadJson`]); the file is named in
/// the `~` form.
pub fn read_json(fs: &SafeFs, display: &Display, path: &Path) -> Result<Option<Value>, Text> {
    let shown = || display.path(path);
    match fs.read_all(path, MAX_LOCAL_BYTES) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|_| common::invalid_json(&shown(), "JSON")),
        Err(ReadError::NotFound) => Ok(None),
        Err(ReadError::Denied) => Err(common::read_denied(&shown())),
        Err(_) => Err(common::read_failed(&shown())),
    }
}

/// `true` for a location on the network or in the device namespace:
/// `\\server\share`, `//server/share`, `\\?\UNC\...`, `\\.\...`. acm does not
/// open these (a disconnected share can stall the listing, a device path can
/// be a pipe). `\\?\C:\...` (a verbatim local drive, as Codex writes it) is
/// local.
pub fn is_network_path(path: &str) -> bool {
    let p = path.trim().replace('/', "\\");
    if let Some(rest) = p.strip_prefix("\\\\?\\") {
        let b = rest.as_bytes();
        return !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\');
    }
    p.starts_with("\\\\")
}

/// Whether `source` (the `source` of an `extraKnownMarketplaces` entry of
/// Copilot's `settings.json`) is a folder on this machine (`directory`, or
/// its older name `local`). The marketplace listing and the scan decide it
/// here: Copilot's CLI may clear the copies of such a marketplace's plugins
/// on any command (docs/PLAN.md), so acm does not check or update them.
pub fn is_copilot_directory_source(source: &Value) -> bool {
    matches!(
        source.get("source").and_then(Value::as_str),
        Some("directory" | "local")
    )
}

/// The names of the folder marketplaces ([`is_copilot_directory_source`])
/// among `extra`, the `extraKnownMarketplaces` of Copilot's
/// `settings.json`.
pub fn copilot_directory_markets(extra: &Value) -> Vec<String> {
    extra
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, e)| e.get("source").is_some_and(is_copilot_directory_source))
        .map(|(name, _)| name.clone())
        .collect()
}

/// A local copy of a marketplace (or, for a folder marketplace, the folder
/// itself).
#[derive(Debug, Clone, PartialEq)]
pub struct MarketCopy {
    /// The marketplace's name in it (or its folder's).
    pub name: String,
    /// The folder of the copy (relative plugin sources start here).
    pub root: PathBuf,
    /// Its `marketplace.json`.
    pub file: PathBuf,
    pub json: Value,
    /// When `marketplace.json` was written (Unix seconds).
    pub at: Option<u64>,
    /// When the harness last brought the copy up to date, as it records it
    /// (ISO 8601), else when `marketplace.json` was written.
    pub date: Option<String>,
}

/// When Copilot last brought each copy of its cache up to date, as it
/// records it (`marketplaces/freshness.json`: `{"<folder>": <ms>}`), by
/// normalised folder, in Unix seconds. Its documentation does not describe
/// the file: anything of another shape is ignored.
pub fn copilot_freshness(paths: &Paths, read: &ReadJson<'_>) -> HashMap<String, u64> {
    read(&paths.copilot_freshness())
        .ok()
        .flatten()
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(dir, at)| {
            let ms = at.as_u64().filter(|ms| *ms > 0)?;
            Some((normalize(Path::new(dir)), ms / 1000))
        })
        .collect()
}

/// Every copy of a marketplace in Copilot's cache
/// (`marketplaces/<key>/` and `marketplaces/_pinned/<key>/`), one per name
/// (the newest `marketplace.json`), in the order of their names; with what
/// could not be read, in the order it was met. A `marketplace.json` reached
/// through a link inside the copy is not read.
pub fn copilot_copies(paths: &Paths, read: &ReadJson<'_>) -> (Vec<MarketCopy>, Vec<Text>) {
    let mut notes = Vec::new();
    let mut copies: HashMap<String, MarketCopy> = HashMap::new();
    let root = paths.copilot_marketplaces();
    let subdirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default()
    };
    // `_pinned/<key>/` holds copies too (measured: newer than the plain one).
    let mut dirs = Vec::new();
    for d in subdirs(&root) {
        let n = d
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if n == "_pinned" {
            dirs.extend(subdirs(&d));
        } else if !n.starts_with('_') && !n.starts_with('.') {
            dirs.push(d);
        }
    }
    dirs.sort();
    let fresh = copilot_freshness(paths, read);
    let display = Display::new(paths.home());
    for dir in dirs {
        for rel in COPILOT_FILES {
            let f = dir.join(rel);
            if through_link(&dir, &f) {
                notes.push(linked(&display.path(&f)));
                break;
            }
            match read(&f) {
                Ok(Some(v)) => {
                    let dir_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let name = v
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or(dir_name);
                    let at = mtime_secs(&f);
                    let newer = copies.get(&name.to_lowercase()).is_none_or(|c| at > c.at);
                    let recorded = fresh.get(&normalize(&dir)).copied();
                    if newer {
                        copies.insert(
                            name.to_lowercase(),
                            MarketCopy {
                                name,
                                root: dir.clone(),
                                file: f,
                                json: v,
                                at,
                                date: recorded.or(at).and_then(iso),
                            },
                        );
                    }
                    break;
                }
                Ok(None) => {}
                Err(m) => {
                    notes.push(m);
                    break;
                }
            }
        }
    }
    let mut keys: Vec<String> = copies.keys().cloned().collect();
    keys.sort();
    let list = keys.into_iter().filter_map(|k| copies.remove(&k)).collect();
    (list, notes)
}

/// The local copy of the marketplace `mkt` that `harness` keeps (see the
/// module docs): `None` when there is none, or it cannot be read (logged).
/// Where a copy is, is decided with the listing of marketplaces
/// ([`crate::market::catalogs::locate`]).
pub fn marketplace_copy(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    mkt: &str,
) -> Option<MarketCopy> {
    catalogs::locate(paths, fs, harness, mkt)
}

/// `YYYY-MM-DDTHH:MM…`, one short line.
pub(crate) fn looks_iso(s: &str) -> bool {
    let b = s.as_bytes();
    s.len() <= 40
        && b.len() >= 16
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && s.bytes().all(|c| c.is_ascii_graphic())
}

/// A version string as kept: one short line, not empty.
fn version_of(v: Option<&Value>) -> Option<String> {
    opt_line(v.and_then(Value::as_str), MAX_VERSION)
}

/// The folder a relative `source` names in `copy` (`./plugins/x`, `x`
/// under `metadata.pluginRoot`, `./` for the copy itself), part by part
/// inside the copy ([`names::join_checked`]). Several when acm cannot tell
/// whether `pluginRoot` applies; the one with a manifest wins.
fn source_dirs(copy: &MarketCopy, rel: &str) -> Vec<PathBuf> {
    let clean = |s: &str| {
        let mut s = s.trim();
        while let Some(rest) = s.strip_prefix("./") {
            s = rest;
        }
        s.trim_end_matches('/').to_string()
    };
    let join = |base: &Path, r: &str| -> Option<PathBuf> {
        if r.is_empty() || r == "." {
            Some(base.to_path_buf())
        } else {
            names::join_checked(base, r).ok()
        }
    };
    let rel = clean(rel);
    let mut out = Vec::new();
    let plugin_root = copy
        .json
        .get("metadata")
        .and_then(|m| m.get("pluginRoot"))
        .and_then(Value::as_str)
        .map(clean)
        .filter(|r| !r.is_empty() && r != ".");
    if let Some(pr) = plugin_root
        && let Some(base) = join(&copy.root, &pr)
        && let Some(d) = join(&base, &rel)
    {
        out.push(d);
    }
    if let Some(d) = join(&copy.root, &rel) {
        out.push(d);
    }
    out
}

/// The manifests a plugin folder of `harness` may have, in the order the
/// harness reads them.
fn manifests(harness: HarnessId, dir: &Path) -> Vec<PathBuf> {
    match harness {
        HarnessId::Copilot => vec![
            dir.join("plugin.json"),
            dir.join(".github").join("plugin").join("plugin.json"),
            dir.join(".claude-plugin").join("plugin.json"),
        ],
        _ => vec![dir.join(".claude-plugin").join("plugin.json")],
    }
}

/// The entry of the plugin `name` in the marketplace `copy` (the exact name
/// first, then without regard to case).
fn entry_of<'a>(copy: &'a MarketCopy, name: &str) -> Option<&'a Value> {
    let plugins = copy.json.get("plugins")?.as_array()?;
    let named = |p: &Value, exact: bool| {
        p.get("name").and_then(Value::as_str).is_some_and(|n| {
            if exact {
                n == name
            } else {
                n.eq_ignore_ascii_case(name)
            }
        })
    };
    plugins
        .iter()
        .find(|p| named(p, true))
        .or_else(|| plugins.iter().find(|p| named(p, false)))
}

/// A plugin kept in a folder of its marketplace's local copy.
#[derive(Debug, Clone, PartialEq)]
pub struct OfferedPlugin {
    /// Its folder in the copy (none when the folder is missing).
    pub dir: Option<PathBuf>,
    /// Its manifest, when it has one.
    pub manifest: Option<Value>,
    /// The version the copy offers (see [`offered_version`]).
    pub version: Option<String>,
}

/// The plugin `name` of `harness` as the copy keeps it, when its `source`
/// is a folder of the copy (see the module docs); `None` otherwise, when
/// its manifest cannot be read, or when a link inside the copy is on the
/// way to its folder or its manifest (stage M: a copy is any repository
/// the person added, so a link in it may point anywhere; as the listing of
/// marketplaces does, [`through_link`]).
pub fn offered_plugin(
    fs: &SafeFs,
    display: &Display,
    copy: &MarketCopy,
    harness: HarnessId,
    name: &str,
) -> Option<OfferedPlugin> {
    let entry = entry_of(copy, name)?;
    // Only a plugin in a folder of the marketplace is here.
    let Some(Value::String(rel)) = entry.get("source") else {
        return None;
    };
    let dirs = source_dirs(copy, rel);
    if dirs.is_empty() {
        // A folder outside the copy (or a name acm does not use).
        return None;
    }
    let refused = |p: &Path| {
        let through = through_link(&copy.root, p);
        if through {
            log::info!(
                "プラグインの写しを読みません: {}",
                linked(&display.path(p)).ja()
            );
        }
        through
    };
    let mut found: Option<(PathBuf, Option<Value>)> = None;
    'dirs: for dir in &dirs {
        if refused(dir) {
            return None;
        }
        for m in manifests(harness, dir) {
            if refused(&m) {
                return None;
            }
            match read_json(fs, display, &m) {
                Ok(Some(v)) => {
                    found = Some((dir.clone(), Some(v)));
                    break 'dirs;
                }
                Ok(None) => {}
                Err(t) => {
                    log::info!("プラグインの manifest を読めません: {}", t.ja());
                    return None;
                }
            }
        }
    }
    let (dir, manifest) = match found {
        Some((d, m)) => (Some(d), m),
        // No manifest: the first folder that exists (the entry may still
        // name a version).
        None => (dirs.into_iter().find(|d| d.is_dir()), None),
    };
    let from_manifest = manifest.as_ref().and_then(|v| version_of(v.get("version")));
    let version = match harness {
        // The manifest's version first, then the entry's (Claude Code's own
        // order).
        HarnessId::Claude => from_manifest.or_else(|| version_of(entry.get("version"))),
        _ => from_manifest,
    };
    Some(OfferedPlugin {
        dir,
        manifest,
        version,
    })
}

/// The version `copy` offers for the plugin `name` of `harness` (see the
/// module docs): `None` when it has none acm can tell (not listed, kept
/// elsewhere than in a folder of the copy, no version).
pub fn offered_version(
    fs: &SafeFs,
    display: &Display,
    copy: &MarketCopy,
    harness: HarnessId,
    name: &str,
) -> Option<String> {
    offered_plugin(fs, display, copy, harness, name)?.version
}

/// What a record of a plugin is tied to: the installed version, with the
/// commit Claude Code records for it (`version` or `version@commit`).
/// `None` without a version.
pub fn fingerprint(f: &PluginFacts) -> Option<String> {
    let v = f.version.as_deref()?;
    Some(match f.git_commit_sha.as_deref() {
        Some(sha) => format!("{v}@{sha}"),
        None => v.to_string(),
    })
}

/// `name` and marketplace of a plugin (`name@marketplace`, or the
/// marketplace the scan read).
fn name_and_market(f: &PluginFacts) -> Option<(&str, &str)> {
    let (name, mkt) = f.key.rsplit_once('@')?;
    Some((name, f.marketplace.as_deref().unwrap_or(mkt)))
}

/// Compares one installed plugin with its local copy: its record, or
/// `None` when acm does not compare it (another harness, a project's or a
/// local scope, no installed version).
fn compare(
    paths: &Paths,
    fs: &SafeFs,
    display: &Display,
    f: &PluginFacts,
    checked_at: &str,
    copies: &mut HashMap<(HarnessId, String), Option<MarketCopy>>,
) -> Option<PluginRecord> {
    if !matches!(f.harness, HarnessId::Claude | HarnessId::Copilot) || f.scope != Scope::User {
        return None;
    }
    let installed = fingerprint(f)?;
    let (name, mkt) = name_and_market(f)?;
    let copy = copies
        .entry((f.harness, mkt.to_lowercase()))
        .or_insert_with(|| marketplace_copy(paths, fs, f.harness, mkt));
    let latest = copy
        .as_ref()
        .and_then(|c| offered_version(fs, display, c, f.harness, name));
    Some(PluginRecord {
        checked_at: checked_at.to_string(),
        installed: Some(installed),
        latest,
        basis: Basis::LocalCopy,
        copy_date: copy.as_ref().and_then(|c| c.date.clone()),
        error: None,
    })
}

/// Compares the installed plugins `targets` with the local copies of their
/// marketplaces and records what it found in `store` (no network, no CLI).
pub fn check(ctx: &CheckCtx<'_>, targets: &[&Asset], store: &mut Store, _part: &mut CheckPart) {
    let fs = SafeFs::new(ctx.paths);
    let display = Display::new(ctx.paths.home());
    let checked_at = iso8601(ctx.now).unwrap_or_default();
    let mut copies = HashMap::new();
    for a in targets {
        if ctx.cancelled() {
            break;
        }
        let Some(f) = a.upd.plugin.as_ref() else {
            continue;
        };
        match compare(ctx.paths, &fs, &display, f, &checked_at, &mut copies) {
            Some(rec) => {
                store.plugins.insert(a.id.clone(), rec);
            }
            None => {
                store.plugins.remove(&a.id);
            }
        }
    }
}

// ---- what a record says -----------------------------------------------------------------

/// What a stored check says about an installed plugin, for the list
/// (`state::overlay`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginView {
    pub state: UpdateState,
    /// The version the copy (or the CLI) has, when acm knows one.
    pub latest: Option<String>,
    /// When the copy was last brought up to date (ISO 8601: the screen
    /// writes the date).
    pub copy_date: Option<String>,
    /// What the comparison found, for the detail.
    pub note: Option<Text>,
}

/// What `rec` says about the installed plugin `f`: `None` when the record
/// is not about the version installed now (updated or reinstalled since).
pub fn view(rec: &PluginRecord, f: &PluginFacts) -> Option<PluginView> {
    let now = fingerprint(f)?;
    if rec.installed.as_deref() != Some(now.as_str()) {
        return None;
    }
    let mut v = PluginView {
        state: UpdateState::Unchecked,
        latest: rec.latest.clone(),
        copy_date: rec.copy_date.clone(),
        note: None,
    };
    match (rec.basis, rec.latest.as_deref()) {
        // The official CLI updated it, or said it was up to date.
        (Basis::Cli, _) => v.state = UpdateState::Latest,
        (Basis::LocalCopy, Some(l)) if Some(l) != f.version.as_deref() => {
            v.state = UpdateState::Available;
            v.note = Some(note::plugin_copy_differs());
        }
        (Basis::LocalCopy, Some(_)) => v.note = Some(note::plugin_copy_same()),
        (Basis::LocalCopy, None) => v.note = Some(note::plugin_no_way()),
    }
    Some(v)
}

// ---- plans (stage 3) ----------------------------------------------------------------------

/// What the new version may bring, read from the plugin's folder in the
/// local copy of its marketplace (its manifest's `hooks`, `mcpServers`,
/// `lspServers`, `dependencies` and `bin`, and the files a plugin keeps
/// them in by default). `known` is false when the copy does not hold the
/// plugin: acm cannot tell in advance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginBrings {
    pub known: bool,
    pub hooks: bool,
    /// Names, cut to one line each.
    pub mcp_servers: Vec<String>,
    /// MCP servers whose names acm did not read (a file it could not).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mcp_unnamed: bool,
    pub lsp_servers: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lsp_unnamed: bool,
    pub dependencies: Vec<String>,
    pub bin: bool,
}

/// What an update by an official CLI is about besides the common parts of
/// [`UpdatePlanInfo`]: the confirmation screen's "what it rewrites"
/// (predicted, not written by acm), what it may bring, and for Copilot the
/// copies it may clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPlanInfo {
    pub harness: HarnessId,
    /// `name@marketplace`
    pub key: String,
    /// What the CLI is expected to rewrite, one sentence each.
    pub predicted: Vec<Text>,
    /// What the version in the local copy holds; `known` is false when the
    /// copy does not hold the plugin, or holds the installed version
    /// (`copy_same`).
    pub brings: PluginBrings,
    /// The local copy offers the installed version (it may be out of
    /// date): the CLI decides, and acm does not know what comes in.
    pub copy_same: bool,
    /// The settings file of the CLI (`~` form).
    pub settings: String,
    /// Copilot: the directory marketplaces of its settings, whose plugins'
    /// copies and `enabledPlugins` entries its CLI may clear on any command.
    pub cleanup_markets: Vec<String>,
    /// Copilot: the copies of plugins from those marketplaces (`~` form,
    /// from the files).
    pub cleanup: Vec<String>,
    /// Copilot: the `enabledPlugins` entries of their plugins
    /// (`name@marketplace`, from the settings read). The check after the
    /// run lets only these go.
    pub cleanup_entries: Vec<String>,
}

/// The command of `harness`'s CLI (Claude Code and Copilot only).
fn program_of(h: HarnessId) -> Option<&'static str> {
    match h {
        HarnessId::Claude => Some("claude"),
        HarnessId::Copilot => Some("copilot"),
        _ => None,
    }
}

/// The settings file whose `enabledPlugins` the CLI of `h` writes.
fn settings_of(paths: &Paths, h: HarnessId) -> PathBuf {
    match h {
        HarnessId::Copilot => paths.copilot_settings(),
        _ => paths.claude_settings(),
    }
}

/// `~` form, user folders elsewhere hidden.
fn shown(paths: &Paths, p: &Path) -> String {
    mask_user_dirs(&Display::new(paths.home()).path(p))
}

/// The arguments of the update of `key` (see the module docs).
fn update_args(h: HarnessId, key: &str) -> Vec<String> {
    let mut args = vec!["plugin".to_string(), "update".to_string(), key.to_string()];
    if h == HarnessId::Claude {
        args.extend(["--scope", "user", "--json"].map(String::from));
    }
    args
}

/// Copilot's folder of the installed plugin `key`
/// (`installed-plugins/<market>/<name>`).
fn copilot_dir(paths: &Paths, key: &str) -> Option<PathBuf> {
    let (name, mkt) = key.rsplit_once('@')?;
    Some(paths.copilot_installed_plugins().join(mkt).join(name))
}

/// The first manifest the plugin folder `dir` of Copilot has.
fn copilot_manifest(dir: &Path) -> Option<PathBuf> {
    manifests(HarnessId::Copilot, dir)
        .into_iter()
        .find(|m| m.is_file())
}

/// A settings file read as the scan reads it (comments allowed): `Ok(None)`
/// when it is missing.
pub(crate) fn read_settings(
    fs: &SafeFs,
    display: &Display,
    path: &Path,
) -> Result<Option<Value>, Text> {
    let shown = || display.path(path);
    match fs.read_all(path, MAX_LOCAL_BYTES) {
        Ok(b) => {
            let text = String::from_utf8_lossy(&b);
            crate::scan::jsonc::parse(text.trim_start_matches('\u{feff}'))
                .map(Some)
                .map_err(|_| common::invalid_json(&shown(), "JSON"))
        }
        Err(ReadError::NotFound) => Ok(None),
        Err(ReadError::Denied) => Err(common::read_denied(&shown())),
        Err(_) => Err(common::read_failed(&shown())),
    }
}

/// `enabledPlugins` of a settings file (`None` without one).
fn enabled_of(settings: Option<&Value>) -> Option<Value> {
    settings.and_then(|s| s.get("enabledPlugins")).cloned()
}

/// The installed record of a plugin, as [`read_record`] read it.
#[derive(Debug, Clone)]
struct Record {
    /// What [`precheck`] compares with the plan: the SHA-256 of Claude
    /// Code's entry (as JSON) or of Copilot's manifest (its bytes).
    digest: String,
    version: Option<String>,
    /// Claude Code: the whole `installed_plugins.json`.
    file: Option<Value>,
}

fn sha256(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Claude Code's record of `key` in the user's scope, in `installed_plugins.json`
/// as read (`v`).
fn claude_entry<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get("plugins")?
        .get(key)?
        .as_array()?
        .iter()
        .find(|e| matches!(e.get("scope").and_then(Value::as_str), None | Some("user")))
}

/// The installed record of `key` in `file` (Claude Code:
/// `installed_plugins.json`; Copilot: the plugin's manifest), as the plan
/// and [`precheck`] read it.
fn read_record(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    key: &str,
    file: &Path,
) -> Result<Record, Text> {
    let display = Display::new(paths.home());
    let p = shown(paths, file);
    let bytes = match fs.read_all(file, MAX_LOCAL_BYTES) {
        Ok(b) => b,
        Err(ReadError::NotFound) => return Err(pp::record_missing(&p, key)),
        Err(_) => return Err(pp::record_unreadable(&p)),
    };
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| {
        log::info!("{} を JSON として読めません", display.path(file));
        pp::record_unreadable(&p)
    })?;
    match harness {
        HarnessId::Claude => {
            let e = claude_entry(&v, key).ok_or_else(|| pp::record_missing(&p, key))?;
            let digest = sha256(&serde_json::to_vec(e).unwrap_or_default());
            Ok(Record {
                digest,
                version: version_of(e.get("version")),
                file: Some(v),
            })
        }
        _ => Ok(Record {
            digest: sha256(&bytes),
            version: version_of(v.get("version")),
            file: None,
        }),
    }
}

/// The file of the installed record of `f` (see [`read_record`]).
fn record_file(paths: &Paths, f: &PluginFacts) -> Result<PathBuf, Text> {
    match f.harness {
        HarnessId::Claude => Ok(paths.claude_installed_plugins()),
        _ => {
            let dir = copilot_dir(paths, &f.key).ok_or_else(pp::no_record)?;
            copilot_manifest(&dir).ok_or_else(|| {
                let p = shown(paths, &dir.join("plugin.json"));
                pp::record_missing(&p, &f.key)
            })
        }
    }
}

/// Every copy under Copilot's `installed-plugins`: `<market>/<plugin>`.
fn copilot_copies_on_disk(paths: &Paths) -> BTreeSet<String> {
    let dirs = |d: &Path| -> Vec<String> {
        std::fs::read_dir(d)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    let root = paths.copilot_installed_plugins();
    let mut out = BTreeSet::new();
    for m in dirs(&root) {
        for p in dirs(&root.join(&m)) {
            out.insert(format!("{m}/{p}"));
        }
    }
    out
}

/// `<market>/<plugin>` is a copy of a directory marketplace's plugin.
fn of_directory(copy: &str, markets: &[String]) -> bool {
    copy.split_once('/')
        .is_some_and(|(m, _)| markets.iter().any(|d| d.eq_ignore_ascii_case(m)))
}

/// The directory marketplaces of Copilot's `settings.json` (`settings`).
fn directory_markets(settings: Option<&Value>) -> Vec<String> {
    settings
        .and_then(|s| s.get("extraKnownMarketplaces"))
        .map(copilot_directory_markets)
        .unwrap_or_default()
}

/// `name@m` names a plugin of one of the directory marketplaces `markets`.
fn entry_of_directory(key: &str, markets: &[String]) -> bool {
    key.rsplit_once('@')
        .is_some_and(|(_, m)| markets.iter().any(|d| d.eq_ignore_ascii_case(m)))
}

/// The keys of `enabled` (an `enabledPlugins` object) that name plugins of
/// the directory marketplaces `markets`, in their order.
fn directory_entries(enabled: Option<&Value>, markets: &[String]) -> Vec<String> {
    enabled
        .and_then(Value::as_object)
        .map(|o| {
            o.keys()
                .filter(|k| entry_of_directory(k, markets))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Names of a manifest's field: the keys of an object, the strings (or the
/// `name`s) of an array; and whether the field names a file.
fn field_names(v: &Value) -> (Vec<String>, bool) {
    let cut = |s: &str| line(s, MAX_NAME);
    match v {
        Value::Object(o) => (o.keys().map(|k| cut(k)).collect(), false),
        Value::Array(a) => (
            a.iter()
                .filter_map(|e| {
                    e.as_str()
                        .or_else(|| e.get("name").and_then(Value::as_str))
                        .map(cut)
                })
                .collect(),
            false,
        ),
        Value::String(_) => (Vec::new(), true),
        _ => (Vec::new(), false),
    }
}

/// The servers (`mcpServers` or `lspServers`) a plugin folder `dir` has:
/// its manifest's field (an object, or a file in the folder), else the
/// default file `default`. The names, and whether some could not be read.
fn servers(
    fs: &SafeFs,
    display: &Display,
    root: &Path,
    dir: &Path,
    manifest: Option<&Value>,
    field: &str,
    default: &str,
) -> (Vec<String>, bool) {
    let from_file = |file: &Path| -> Option<(Vec<String>, bool)> {
        // A file reached through a link inside the copy is not read: its
        // servers have no names acm knows.
        if through_link(root, file) {
            return Some((Vec::new(), true));
        }
        match read_json(fs, display, file) {
            Ok(Some(v)) => {
                let inner = v.get(field).unwrap_or(&v);
                Some((field_names(inner).0, false))
            }
            Ok(None) => None,
            Err(_) => Some((Vec::new(), true)),
        }
    };
    if let Some(v) = manifest.and_then(|m| m.get(field)) {
        let (names, is_file) = field_names(v);
        if !is_file {
            return (names, false);
        }
        // A file named by the manifest, inside the folder only.
        let rel = v.as_str().unwrap_or_default();
        let rel = rel.trim_start_matches("./");
        return match names::join_checked(dir, rel) {
            Ok(f) => from_file(&f).unwrap_or((Vec::new(), true)),
            Err(_) => (Vec::new(), true),
        };
    }
    from_file(&dir.join(default)).unwrap_or_default()
}

/// What the plugin folder of `offered`, below the copy `root`, holds that
/// runs or reaches out (see [`PluginBrings`]). Not known when a link inside
/// the copy is on the way to one of the places looked at.
fn brings_of(
    fs: &SafeFs,
    display: &Display,
    root: &Path,
    harness: HarnessId,
    offered: &OfferedPlugin,
) -> PluginBrings {
    let Some(dir) = offered.dir.as_deref() else {
        return PluginBrings::default();
    };
    let places = [
        "hooks/hooks.json",
        "hooks.json",
        ".mcp.json",
        ".lsp.json",
        "bin",
    ];
    if places.iter().any(|p| through_link(root, &dir.join(p))) {
        return PluginBrings::default();
    }
    let m = offered.manifest.as_ref();
    let present = |rel: &str| dir.join(rel).exists();
    // The default places: `hooks/hooks.json`, `.mcp.json` and `.lsp.json`
    // (Claude Code's plugin reference); Copilot also reads `hooks.json` at
    // the top (inferred from its plugin reference, not measured).
    let hooks = m.and_then(|m| m.get("hooks")).is_some_and(|h| !h.is_null())
        || present("hooks/hooks.json")
        || (harness == HarnessId::Copilot && present("hooks.json"));
    let (mcp_servers, mcp_unnamed) = servers(fs, display, root, dir, m, "mcpServers", ".mcp.json");
    let (lsp_servers, lsp_unnamed) = servers(fs, display, root, dir, m, "lspServers", ".lsp.json");
    let dependencies = m
        .and_then(|m| m.get("dependencies"))
        .map(|d| field_names(d).0)
        .unwrap_or_default();
    let bin =
        m.and_then(|m| m.get("bin")).is_some_and(|b| !b.is_null()) || dir.join("bin").is_dir();
    PluginBrings {
        known: true,
        hooks,
        mcp_unnamed,
        mcp_servers,
        lsp_unnamed,
        lsp_servers,
        dependencies,
        bin,
    }
}

/// The host a marketplace's or a plugin's `source` (`{"source": "github",
/// "repo"}`, `git` / `url` / `git-subdir` with `url`, `npm`) is fetched
/// from; `Ok(None)` for a folder or a file on this computer, `Err(())` for
/// one acm does not read.
fn source_host(source: &Value) -> Result<Option<String>, ()> {
    let kind = source.get("source").and_then(Value::as_str).unwrap_or("");
    let url = || source.get("url").and_then(Value::as_str);
    match kind {
        "github" => Ok(Some("github.com".into())),
        "git" | "url" | "git-subdir" => {
            let u = url().ok_or(())?;
            if super::git::is_local_url(u) {
                Ok(super::git::remote_host(u))
            } else {
                super::git::remote_host(u).map(Some).ok_or(())
            }
        }
        "npm" => Ok(Some(
            source
                .get("registry")
                .and_then(Value::as_str)
                .and_then(super::git::remote_host)
                .unwrap_or_else(|| "registry.npmjs.org".into()),
        )),
        "directory" | "local" | "file" => Ok(None),
        _ => Err(()),
    }
}

/// The server of a folder or file `source` (`directory`, `local`, `file`)
/// kept on another computer: a UNC path, a `file://server/...` URL or a
/// drive letter mapped to a share (`Z:`), as git's remotes are read
/// ([`super::git::remote_host`]). `None` for one on this computer, or one
/// without a path.
fn share_of(source: &Value) -> Option<String> {
    let kind = source.get("source").and_then(Value::as_str)?;
    if !matches!(kind, "directory" | "local" | "file") {
        return None;
    }
    let p = source
        .get("path")
        .or_else(|| source.get("url"))
        .and_then(Value::as_str)?;
    super::git::is_local_url(p)
        .then(|| super::git::remote_host(p))
        .flatten()
}

/// The `source` of the marketplace `mkt` as `harness` records it (Claude
/// Code: `known_marketplaces.json`; Copilot: `extraKnownMarketplaces` of
/// its `settings.json`).
fn market_source(
    paths: &Paths,
    fs: &SafeFs,
    display: &Display,
    harness: HarnessId,
    mkt: &str,
) -> Option<Value> {
    match harness {
        HarnessId::Claude => read_json(fs, display, &paths.claude_known_marketplaces())
            .ok()
            .flatten()
            .and_then(|v| v.get(mkt).and_then(|e| e.get("source")).cloned()),
        _ => read_settings(fs, display, &paths.copilot_settings())
            .ok()
            .flatten()
            .and_then(|v| {
                v.get("extraKnownMarketplaces")
                    .and_then(|m| m.get(mkt))
                    .and_then(|e| e.get("source"))
                    .cloned()
            }),
    }
}

/// Where the CLI connects for the update of `name@mkt` (`source`: the
/// marketplace's; `brings`: what the version in the local copy names), and
/// whether a place acm cannot read is left out (a caution says so): a
/// source acm does not read, or no entry of the plugin in a local copy acm
/// reads (its own source is then not known). One row per host and reason:
/// a host met for two reasons is listed twice, so that neither reason is
/// lost (Copilot's `gh` and a GitHub marketplace, say).
fn network_of(
    harness: HarnessId,
    source: Option<&Value>,
    name: &str,
    copy: Option<&MarketCopy>,
    brings: &PluginBrings,
) -> (Vec<NetworkUse>, bool) {
    let mut uses: Vec<NetworkUse> = Vec::new();
    let mut unknown = false;
    let add = |host: String, what: Text, uses: &mut Vec<NetworkUse>| {
        let host = line(&host, MAX_NAME);
        if !uses
            .iter()
            .any(|u| u.host.eq_ignore_ascii_case(&host) && u.what == what)
        {
            uses.push(NetworkUse {
                host,
                what,
                count: None,
            });
        }
    };
    // The marketplace's own source, as the harness records it (a folder
    // on a share is read from its server).
    match source.map(source_host) {
        Some(Ok(Some(host))) => add(host, pp::fetches(), &mut uses),
        Some(Ok(None)) => {
            if let Some(host) = source.and_then(share_of) {
                add(host, pp::share(), &mut uses);
            }
        }
        Some(Err(())) | None => unknown = true,
    }
    // The plugin's own source, from its entry in the local copy: a folder
    // of the marketplace (a relative path) or a place of its own.
    match copy
        .and_then(|c| entry_of(c, name))
        .and_then(|e| e.get("source"))
    {
        Some(src) if src.is_object() => {
            let npm = src.get("source").and_then(Value::as_str) == Some("npm");
            match source_host(src) {
                Ok(Some(host)) => add(host, if npm { pp::npm() } else { pp::fetches() }, &mut uses),
                Ok(None) => {
                    if let Some(host) = share_of(src) {
                        add(host, pp::share(), &mut uses);
                    }
                }
                Err(()) => unknown = true,
            }
        }
        Some(Value::String(_)) => {}
        // No copy acm reads, no entry of the plugin, or a source of
        // another shape: where the plugin comes from is not known.
        _ => unknown = true,
    }
    // The dependencies the version in the copy names (Claude Code installs
    // them with npm or Bun, whose default registry is npm's).
    if !brings.dependencies.is_empty() {
        add("registry.npmjs.org".into(), pp::dependencies(), &mut uses);
    }
    match harness {
        // Measured with a folder marketplace (tests/cli_real.rs, Claude Code
        // 2.1.310): every `claude plugin` command connected to Anthropic
        // (160.79.104.10:443 and 2607:6bc0::10:443), with
        // `DISABLE_TELEMETRY=1` too; with
        // `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` (which acm sets,
        // `super::CLAUDE_ENV`) none was seen. The CLI decides: the row says
        // it may.
        HarnessId::Claude => add("api.anthropic.com".into(), pp::anthropic(), &mut uses),
        // Copilot 1.0.114 asked `gh auth token --hostname github.com` on
        // every command; with no sign-in it connected nowhere (measured).
        _ => add("github.com".into(), pp::copilot_github(), &mut uses),
    }
    (uses, unknown)
}

/// Why acm does not start `program` (the CLI of a plugin): not found, or
/// sent elsewhere by an environment variable.
fn cli_refusal(paths: &Paths, harness: HarnessId, program: &str, state: CliState) -> Option<Text> {
    match state {
        CliState::Ready => {}
        CliState::Missing => return Some(reason::plugin_cli_missing(harness.name(), program)),
        CliState::Moved(var) => return Some(reason::plugin_cli_moved(var, program)),
    }
    paths
        .cli_moved(program)
        .map(|var| reason::plugin_cli_moved(var, program))
}

/// The command of an update by the official CLI (`expect`:
/// [`Expect::PluginUpdate`]), resolved now, started in `~/.acm/run`
/// (see the module docs).
pub fn command(paths: &Paths, expect: Expect, asset_id: &str) -> Result<CliCommand, WriteError> {
    let Expect::PluginUpdate { harness, key, .. } = &expect else {
        return Err(broken());
    };
    let (harness, key) = (*harness, key.clone());
    let program = program_of(harness).ok_or_else(broken)?;
    if !crate::write::toggle::valid_plugin_key(&key) {
        return Err(broken());
    }
    let spec =
        crate::cli::resolve_in(program, &paths.cli_search()).map_err(|e| WriteError::CliStart {
            code: crate::cli::RunError::Resolve(e.clone()).code(),
            reason: e.text(paths),
        })?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    Ok(CliCommand {
        harness: Some(harness),
        program: program.to_string(),
        args: update_args(harness, &key),
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: asset_id.to_string(),
        expect,
        cwd: Some(paths.run_dir()),
        cwd_shown: Some(shown(paths, &paths.run_dir())),
        timeout: Some(UPDATE_TIMEOUT),
    })
}

/// A plan that updates the plugin `asset` with its official CLI (see the
/// module docs). It reads files only: no network, no CLI.
pub fn plan(ctx: &CheckCtx<'_>, scan: &AssetsResponse, asset: &Asset) -> Result<Plan, UpdateError> {
    let paths = ctx.paths;
    let refused = UpdateError::not_updatable;
    let f = asset
        .upd
        .plugin
        .as_ref()
        .ok_or_else(|| refused(pp::no_record()))?;
    let (program, state, method) = match f.harness {
        HarnessId::Claude => ("claude", scan.cli.claude, UpdateMethod::ClaudePlugin),
        HarnessId::Copilot => ("copilot", scan.cli.copilot, UpdateMethod::CopilotPlugin),
        _ => return Err(refused(pp::other_harness())),
    };
    if let Some(why) = reason::plugin_scope(f.scope) {
        return Err(refused(why));
    }
    let Some((name, mkt)) = name_and_market(f).filter(|_| f.marketplace.is_some()) else {
        return Err(refused(reason::copilot_direct()));
    };
    if f.from_directory {
        return Err(refused(reason::copilot_directory()));
    }
    if !crate::write::toggle::valid_plugin_key(&f.key) {
        return Err(refused(reason::plugin_bad_key()));
    }
    if f.version.is_none() {
        return Err(refused(reason::plugin_no_version()));
    }
    if let Some(why) = cli_refusal(paths, f.harness, program, state) {
        return Err(refused(why));
    }
    let fs = SafeFs::new(paths);
    let display = Display::new(paths.home());
    let installed = record_file(paths, f).map_err(refused)?;
    let record = read_record(paths, &fs, f.harness, &f.key, &installed).map_err(refused)?;
    let settings = settings_of(paths, f.harness);
    let settings_now = read_settings(&fs, &display, &settings).map_err(refused)?;
    let dir_markets = match f.harness {
        HarnessId::Copilot => directory_markets(settings_now.as_ref()),
        _ => Vec::new(),
    };
    if dir_markets.iter().any(|m| m.eq_ignore_ascii_case(mkt)) {
        return Err(refused(reason::copilot_directory()));
    }

    let from = f.version.clone().unwrap_or_default();
    // What the new version may bring, from the local copy. A copy that
    // offers the installed version tells nothing about the next one (it
    // may be out of date): what it holds is installed already.
    let copy = marketplace_copy(paths, &fs, f.harness, mkt);
    let offered = copy
        .as_ref()
        .and_then(|c| offered_plugin(&fs, &display, c, f.harness, name));
    let copy_same = offered
        .as_ref()
        .is_some_and(|o| o.version.as_deref() == Some(from.as_str()));
    let brings = offered
        .as_ref()
        .zip(copy.as_ref())
        .filter(|_| !copy_same)
        .map(|(o, c)| brings_of(&fs, &display, &c.root, f.harness, o))
        .unwrap_or_default();
    // What the new version may bring (`brings`) and the copies Copilot may
    // clear (`cleanup`) are said by the screen from `plugin`; the cautions
    // hold the other facts of this plan only (not said twice).
    let mut cautions = Vec::new();
    if f.harness == HarnessId::Claude {
        cautions.push(pp::stops_for_command());
    }
    let source = market_source(paths, &fs, &display, f.harness, mkt);
    let (network, unknown_source) =
        network_of(f.harness, source.as_ref(), name, copy.as_ref(), &brings);
    if unknown_source {
        cautions.push(pp::source_unknown());
    }
    if f.harness == HarnessId::Claude && !brings.known {
        cautions.push(pp::dependencies_unknown());
    }

    // What the CLI is expected to rewrite.
    let mut predicted = Vec::new();
    let mut cleanup = Vec::new();
    let mut cleanup_entries = Vec::new();
    let kept = match f.harness {
        HarnessId::Claude => {
            let file = shown(paths, &installed);
            predicted.push(pp::claude_record(&file, &f.key));
            let cache = paths
                .claude_dir()
                .join("plugins")
                .join("cache")
                .join(mkt)
                .join(name);
            predicted.push(pp::claude_cache(&shown(paths, &cache)));
            // A folder marketplace is read where it is: no copy to pull.
            let folder_market = source
                .as_ref()
                .is_some_and(|s| matches!(source_host(s), Ok(None)));
            if let Some(c) = copy.as_ref().filter(|_| !folder_market) {
                predicted.push(pp::claude_copy(&shown(paths, &c.root)));
            }
            vec![installed.clone(), settings.clone()]
        }
        _ => {
            if let Some(dir) = copilot_dir(paths, &f.key) {
                predicted.push(pp::copilot_files(&shown(paths, &dir)));
            }
            // Measured with 1.0.114: the copy of a git marketplace under
            // `%LOCALAPPDATA%/copilot/marketplaces/` is fetched again (and
            // its `freshness.json` written), and `config.json` changes.
            predicted.push(pp::copilot_copy(&shown(
                paths,
                &paths.copilot_marketplaces(),
            )));
            predicted.push(pp::copilot_config(&shown(paths, &paths.copilot_config())));
            // Copilot clears the plugins of directory marketplaces on any
            // command (measured with 1.0.114: their `enabledPlugins`
            // entries, as it keeps no copy of them): both are named here,
            // and the check after the run lets only these entries go.
            cleanup = copilot_copies_on_disk(paths)
                .into_iter()
                .filter(|c| of_directory(c, &dir_markets))
                .map(|c| shown(paths, &paths.copilot_installed_plugins().join(c)))
                .collect();
            cleanup_entries =
                directory_entries(enabled_of(settings_now.as_ref()).as_ref(), &dir_markets);
            vec![settings.clone(), installed.clone()]
        }
    };

    // The version the copy offers, when it differs (else the CLI decides).
    // It may be older than the installed one: "a different version".
    let to = offered
        .as_ref()
        .and_then(|o| o.version.clone())
        .filter(|v| *v != from)
        .unwrap_or_default();
    let mut readers: Vec<HarnessId> = asset.readers.iter().map(|r| r.harness).collect();
    readers.sort();
    readers.dedup();
    let subject = UpdateSubject {
        asset_name: asset.name.clone(),
        method,
        from: from.clone(),
        to: to.clone(),
        origin: f.key.clone(),
        lock: None,
        git: None,
        created_dirs: Vec::new(),
        dir_roots: Vec::new(),
        assets: vec![asset.id.clone()],
    };
    let info = UpdatePlanInfo {
        method,
        asset_id: asset.id.clone(),
        asset_name: asset.name.clone(),
        from,
        to,
        origin: f.key.clone(),
        readers,
        restart: true,
        undo: UndoScope::None,
        folder: None,
        commits: None,
        network,
        cautions,
        affected_assets: Vec::new(),
        other_files: None,
        git: None,
        plugin: Some(PluginPlanInfo {
            harness: f.harness,
            key: f.key.clone(),
            predicted,
            brings,
            copy_same,
            settings: shown(paths, &settings),
            cleanup_markets: dir_markets.clone(),
            cleanup,
            cleanup_entries: cleanup_entries.clone(),
        }),
    };
    let expect = Expect::PluginUpdate {
        harness: f.harness,
        key: f.key.clone(),
        installed,
        settings,
        record: record.digest,
        cleanup: cleanup_entries,
    };
    let cmd = command(paths, expect, &asset.id)?;
    let plan = Plan::new(
        PlanKind::Update,
        subject.title(),
        Some(asset.id.clone()),
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject))
    .with_commands(vec![cmd])
    .with_kept(kept)
    .with_update(info);
    log::info!(
        "プラグインの更新を計画しました({}、{} の CLI)",
        f.key,
        f.harness.name()
    );
    Ok(plan)
}

/// An expectation acm does not make (a broken plan or record).
fn broken() -> WriteError {
    WriteError::Unsupported(git_plan::not_a_plan_of_acm())
}

/// The checked parts of a CLI update's command.
struct Checked<'a> {
    harness: HarnessId,
    program: &'static str,
    key: &'a str,
    installed: &'a Path,
    settings: &'a Path,
    record: &'a str,
    /// The entries the confirmation named as ones Copilot may take out.
    cleanup: &'a [String],
}

/// The command is one [`command`] makes: the CLI of its harness, the
/// arguments of the update of its key (nothing else: no `-y`, no
/// `--accept-command`), started in `~/.acm/run`.
fn checked<'a>(paths: &Paths, cmd: &'a CliCommand) -> Result<Checked<'a>, WriteError> {
    let Expect::PluginUpdate {
        harness,
        key,
        installed,
        settings,
        record,
        cleanup,
    } = &cmd.expect
    else {
        return Err(broken());
    };
    let program = program_of(*harness).ok_or_else(broken)?;
    let ok = cmd.program == program
        && cmd.harness == Some(*harness)
        && crate::write::toggle::valid_plugin_key(key)
        && cmd.args == update_args(*harness, key)
        && cmd
            .cwd
            .as_ref()
            .is_some_and(|c| names::same(c, &paths.run_dir()))
        && *settings == settings_of(paths, *harness)
        && installed.is_absolute()
        && (*harness == HarnessId::Copilot || cleanup.is_empty());
    if !ok {
        return Err(broken());
    }
    Ok(Checked {
        harness: *harness,
        program,
        key,
        installed,
        settings,
        record,
        cleanup,
    })
}

/// `~/.acm/run`, made when it is missing: a real, empty folder of acm's
/// own (no link on the way from `~/.acm`). Otherwise the CLI is not
/// started there (`not_updatable` for an update).
fn ensure_run_dir(paths: &Paths) -> Result<(), WriteError> {
    run_dir_ready(paths).map_err(|reason| WriteError::Refused {
        code: UpdateCode::NotUpdatable.as_str(),
        reason,
        paths: Vec::new(),
    })
}

/// [`ensure_run_dir`] for any command acm starts in `~/.acm/run` (the P4b
/// switches too): why the CLI is not started there.
pub fn run_dir_ready(paths: &Paths) -> Result<(), Text> {
    let dir = paths.run_dir();
    let refused = || pp::run_dir_unusable(&shown(paths, &dir));
    let real_dir = |p: &Path| {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
    };
    let state = paths.state_dir();
    if !state.exists() {
        std::fs::create_dir(&state).map_err(|_| refused())?;
    }
    if !real_dir(&state) {
        return Err(refused());
    }
    if !dir.exists() {
        std::fs::create_dir(&dir).map_err(|_| refused())?;
    }
    if !real_dir(&dir) {
        return Err(refused());
    }
    let empty = std::fs::read_dir(&dir).is_ok_and(|mut rd| rd.next().is_none());
    if !empty {
        log::info!("~/.acm/run が空ではないため、CLI を起動しません");
        return Err(refused());
    }
    Ok(())
}

/// Right before the CLI runs: the command is one acm makes, the CLI still
/// writes where acm reads, `~/.acm/run` is an empty folder of acm's own,
/// and the installed record is the one planned (else `stale`, and nothing
/// is started). For Copilot, the marketplace is still not a directory one.
pub fn precheck(paths: &Paths, cmd: &CliCommand) -> Result<PluginBefore, WriteError> {
    let c = checked(paths, cmd)?;
    if let Some(var) = paths.cli_moved(c.program) {
        return Err(WriteError::Refused {
            code: UpdateCode::NotUpdatable.as_str(),
            reason: reason::plugin_cli_moved(var, c.program),
            paths: Vec::new(),
        });
    }
    ensure_run_dir(paths)?;
    let fs = SafeFs::new(paths);
    let display = Display::new(paths.home());
    let stale = || WriteError::Stale(shown(paths, c.installed));
    let rec = read_record(paths, &fs, c.harness, c.key, c.installed).map_err(|t| {
        log::info!("プラグインの記録を読み直せませんでした: {}", t.ja());
        stale()
    })?;
    if rec.digest != c.record {
        log::info!("プラグインの記録が計画の後に変わりました({})", c.key);
        return Err(stale());
    }
    let settings = read_settings(&fs, &display, c.settings)
        .map_err(|why| WriteError::Parse(shown(paths, c.settings), why))?;
    let mut before = PluginBefore {
        installed: rec.file,
        enabled: enabled_of(settings.as_ref()),
        version: rec.version,
        ..PluginBefore::default()
    };
    if c.harness == HarnessId::Copilot {
        before.directory_markets = directory_markets(settings.as_ref());
        let mkt = c.key.rsplit_once('@').map(|(_, m)| m).unwrap_or_default();
        if before
            .directory_markets
            .iter()
            .any(|m| m.eq_ignore_ascii_case(mkt))
        {
            return Err(WriteError::Refused {
                code: UpdateCode::NotUpdatable.as_str(),
                reason: reason::copilot_directory(),
                paths: Vec::new(),
            });
        }
        // An entry of a directory marketplace's plugin that the
        // confirmation did not name (installed since): plan again.
        let entries = directory_entries(before.enabled.as_ref(), &before.directory_markets);
        if entries.iter().any(|e| !c.cleanup.contains(e)) {
            log::info!("directory の marketplace のプラグインの項目が計画の後に増えました");
            return Err(WriteError::Stale(shown(paths, c.settings)));
        }
        before.copies = copilot_copies_on_disk(paths);
        before.contents =
            copilot_dir(paths, c.key).and_then(|d| folder_contents(&fs, &d, FOLDER_LIMITS));
    }
    Ok(before)
}

/// The failure of an update after the CLI ran (nothing is undone; the
/// engine adds the backup's place and the CLI's output).
fn cli_error(code: &'static str, reason: Text) -> WriteError {
    WriteError::Cli {
        code,
        reason,
        output: None,
        dir: String::new(),
    }
}

/// The CLI did not end with 0.
fn exit_error(prog: &str, code: Option<i32>) -> WriteError {
    cli_error(
        "cli_failed",
        match code {
            Some(c) => pp::exit_code(prog, c),
            None => pp::exit_none(prog),
        },
    )
}

/// The last line of `stdout` that is not empty, as a JSON object.
fn last_json(stdout: &str) -> Option<Value> {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty())?;
    serde_json::from_str::<Value>(line.trim())
        .ok()
        .filter(Value::is_object)
}

/// A string of the CLI's answer, as acm shows it: one short line, the
/// home as `~`, addresses masked.
fn answer_text(paths: &Paths, v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    let s = crate::scan::mcp::mask_urls_in(s);
    let s = crate::write::engine::home_shown(paths, &s);
    let s = line(&s, 200);
    (!s.is_empty()).then_some(s)
}

/// `v` without the records of `key` (Claude Code's `installed_plugins.json`).
fn without_key(v: Option<&Value>, key: &str) -> Value {
    let mut v = v.cloned().unwrap_or(Value::Null);
    if let Some(p) = v.get_mut("plugins").and_then(Value::as_object_mut) {
        p.shift_remove(key);
    }
    v
}

/// The records of `key` in another scope than the user's.
fn other_scopes(v: Option<&Value>, key: &str) -> Vec<Value> {
    v.and_then(|v| v.get("plugins"))
        .and_then(|p| p.get(key))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|e| !matches!(e.get("scope").and_then(Value::as_str), None | Some("user")))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// What is left in `~/.acm/run` after the run: a caution.
fn run_dir_note(paths: &Paths, notes: &mut Vec<Text>) {
    notes.extend(run_dir_left(paths));
}

/// The caution when a CLI left something in `~/.acm/run` (after an update
/// or a switch started there).
pub fn run_dir_left(paths: &Paths) -> Option<Text> {
    let left = std::fs::read_dir(paths.run_dir()).is_ok_and(|mut rd| rd.next().is_some());
    left.then(|| pp::run_dir_left(&shown(paths, &paths.run_dir())))
}

/// After the CLI ran: whether its answer and the files say the plugin was
/// updated, was up to date, or was skipped. A failure is not undone. See
/// the module docs.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    out: &RunOutput,
    before: &PluginBefore,
) -> Result<Verified, WriteError> {
    let c = checked(paths, cmd)?;
    let v = match c.harness {
        HarnessId::Claude => verify_claude(paths, &c, out, before),
        _ => verify_copilot(paths, &c, out, before),
    }?;
    log::info!(
        "プラグインの更新を確かめました({}、{:?})",
        c.key,
        v.outcome.as_ref().map(|o| o.kind)
    );
    Ok(v)
}

/// Claude Code: the JSON on the last line (measured with 2.1.310:
/// `{"command":"update","outcome":"ok","updateOutcome":"updated",
/// "oldVersion":"1.0.0","newVersion":"1.1.0",...}` with exit 0,
/// `"updateOutcome":"up_to_date"` with exit 0, `"outcome":"failed",
/// "failureCode":"not_found"` with exit 1), then `installed_plugins.json`
/// and `enabledPlugins`.
fn verify_claude(
    paths: &Paths,
    c: &Checked<'_>,
    out: &RunOutput,
    before: &PluginBefore,
) -> Result<Verified, WriteError> {
    let prog = c.program;
    let Some(j) = last_json(&out.stdout) else {
        return Err(match out.code {
            Some(0) => cli_error("cli_unexpected", pp::no_answer(prog)),
            code => exit_error(prog, code),
        });
    };
    if j.get("shownCommand").is_some_and(|v| !v.is_null()) {
        log::info!("marketplace が宣言したコマンドの承認を求められたため、更新しませんでした");
        return Err(cli_error(
            UpdateCode::CliRefusedCommand.as_str(),
            pp::refused_command(),
        ));
    }
    match j.get("outcome").and_then(Value::as_str) {
        Some("ok") => {}
        Some("failed") => {
            let reason = match j.get("failureCode").and_then(Value::as_str) {
                Some(code) => pp::failed(prog, code),
                None => pp::failed_no_code(prog),
            };
            return Err(cli_error("cli_failed", reason));
        }
        _ => return Err(cli_error("cli_unexpected", pp::unknown_answer(prog))),
    }
    if out.code != Some(0) {
        return Err(exit_error(prog, out.code));
    }
    let kind = match j.get("updateOutcome").and_then(Value::as_str) {
        Some("updated") => OutcomeKind::Updated,
        Some("up_to_date") => OutcomeKind::UpToDate,
        Some("skipped") => OutcomeKind::Skipped,
        _ => return Err(cli_error("cli_unexpected", pp::unknown_answer(prog))),
    };
    let old = j
        .get("oldVersion")
        .and_then(|v| version_of(Some(v)))
        .or_else(|| before.version.clone());
    let new = version_of(j.get("newVersion"));

    // The records as the CLI left them.
    let fs = SafeFs::new(paths);
    let display = Display::new(paths.home());
    let p = shown(paths, c.installed);
    let after: Value = fs
        .read_all(c.installed, MAX_LOCAL_BYTES)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| cli_error("cli_failed", pp::record_unreadable(&p)))?;
    if without_key(before.installed.as_ref(), c.key) != without_key(Some(&after), c.key)
        || other_scopes(before.installed.as_ref(), c.key) != other_scopes(Some(&after), c.key)
    {
        return Err(cli_error("cli_unexpected", pp::others_changed(prog, &p)));
    }
    let settings = read_settings(&fs, &display, c.settings).ok().flatten();
    if enabled_of(settings.as_ref()) != before.enabled {
        let s = shown(paths, c.settings);
        return Err(cli_error("cli_unexpected", pp::enabled_changed(prog, &s)));
    }
    let entry = claude_entry(&after, c.key);
    let now = entry.and_then(|e| version_of(e.get("version")));
    let mut notes = Vec::new();
    let outcome = match kind {
        OutcomeKind::Updated => {
            // Without the new version, the record cannot be checked (the
            // record itself is what is checked, not the CLI's word).
            let Some(want) = new.clone() else {
                return Err(cli_error("cli_unexpected", pp::no_new_version(prog)));
            };
            if now.as_deref() != Some(want.as_str()) {
                return Err(cli_error(
                    "cli_failed",
                    pp::not_recorded(prog, &p, c.key, &want),
                ));
            }
            // "Updated" to the version it had, and the record as it was.
            let was = before
                .installed
                .as_ref()
                .and_then(|v| claude_entry(v, c.key));
            if entry == was {
                return Err(cli_error(
                    "cli_failed",
                    pp::record_unchanged(prog, &p, c.key),
                ));
            }
            let path = entry
                .and_then(|e| e.get("installPath"))
                .and_then(Value::as_str)
                .map(PathBuf::from);
            if !path.is_some_and(|d| d.is_absolute() && d.is_dir()) {
                return Err(cli_error(
                    "cli_failed",
                    pp::install_path_missing(prog, &p, c.key),
                ));
            }
            UpdateOutcome {
                kind,
                from: old,
                to: Some(want),
            }
        }
        OutcomeKind::UpToDate => UpdateOutcome {
            kind,
            from: old,
            to: now.or(new),
        },
        OutcomeKind::Skipped => {
            notes.push(match answer_text(paths, j.get("skipReason")) {
                Some(r) => pp::skipped(&r),
                None => pp::skipped_no_reason(),
            });
            UpdateOutcome {
                kind,
                from: old,
                to: None,
            }
        }
        // The kinds of the marketplaces (stage M) are no answer of an
        // update (read as one of the three above).
        OutcomeKind::Added
        | OutcomeKind::AlreadyAdded
        | OutcomeKind::Removed
        | OutcomeKind::Listed => {
            return Err(cli_error("cli_unexpected", pp::unknown_answer(prog)));
        }
    };
    run_dir_note(paths, &mut notes);
    Ok(Verified {
        notes,
        outcome: Some(outcome),
    })
}

/// Copilot: no JSON (measured with 1.0.114, exit 0 both: `Plugin "x@m"
/// updated successfully (v0.1.0 → v0.2.0).` and `... (v0.2.0, already at
/// latest).`; the words only tell the two apart); exit 0, the plugin's
/// `plugin.json` with a version, and `enabledPlugins` as it was. Copilot
/// may clear the copies of plugins from directory marketplaces (and the
/// `enabledPlugins` entries the confirmation named): what it cleared is a
/// caution, as are copies of other plugins that are gone; any other change
/// of `enabledPlugins` is unexpected. "Already at latest" with the plugin's
/// folder changed is an update that kept the version (a caution names the
/// files).
fn verify_copilot(
    paths: &Paths,
    c: &Checked<'_>,
    out: &RunOutput,
    before: &PluginBefore,
) -> Result<Verified, WriteError> {
    let prog = c.program;
    if out.code != Some(0) {
        return Err(exit_error(prog, out.code));
    }
    let fs = SafeFs::new(paths);
    let display = Display::new(paths.home());
    let dir = copilot_dir(paths, c.key).ok_or_else(broken)?;
    let dir_shown = shown(paths, &dir);
    let manifest = copilot_manifest(&dir)
        .ok_or_else(|| cli_error("cli_failed", pp::manifest_gone(prog, &dir_shown)))?;
    let v = read_json(&fs, &display, &manifest)
        .ok()
        .flatten()
        .ok_or_else(|| cli_error("cli_failed", pp::manifest_gone(prog, &dir_shown)))?;
    let Some(version) = version_of(v.get("version")) else {
        let m = shown(paths, &manifest);
        return Err(cli_error("cli_unexpected", pp::no_version_after(prog, &m)));
    };

    // `enabledPlugins`: only entries of directory marketplaces may go.
    let settings = read_settings(&fs, &display, c.settings).ok().flatten();
    let now = enabled_of(settings.as_ref());
    let s = shown(paths, c.settings);
    let mut cleared_entries: Vec<String> = Vec::new();
    if now != before.enabled {
        // No `enabledPlugins` (any more) is an empty one.
        let map = |v: &Option<Value>| match v {
            None => Some(serde_json::Map::new()),
            Some(Value::Object(o)) => Some(o.clone()),
            Some(_) => None,
        };
        let (Some(was), Some(is)) = (map(&before.enabled), map(&now)) else {
            return Err(cli_error("cli_unexpected", pp::enabled_changed(prog, &s)));
        };
        let changed = was
            .iter()
            .any(|(k, val)| is.get(k).is_some_and(|x| x != val))
            || is.keys().any(|k| !was.contains_key(k));
        let gone: Vec<&String> = was.keys().filter(|k| !is.contains_key(*k)).collect();
        // Only the entries the confirmation named may go.
        let announced = gone
            .iter()
            .all(|k| entry_of_directory(k, &before.directory_markets) && c.cleanup.contains(*k));
        if changed || !announced {
            return Err(cli_error("cli_unexpected", pp::enabled_changed(prog, &s)));
        }
        cleared_entries = gone.into_iter().map(|k| line(k, MAX_NAME)).collect();
    }

    let mut notes = Vec::new();
    let copies = copilot_copies_on_disk(paths);
    let gone: Vec<&String> = before.copies.difference(&copies).collect();
    let shown_copy = |c: &String| shown(paths, &paths.copilot_installed_plugins().join(c));
    let (cleared, others): (Vec<&String>, Vec<&String>) = gone
        .into_iter()
        .partition(|c| of_directory(c, &before.directory_markets));
    if !cleared.is_empty() {
        let list: Vec<String> = cleared.into_iter().map(shown_copy).collect();
        notes.push(pp::cleared_directory(&git_plan::names(&list)));
    }
    if !cleared_entries.is_empty() {
        notes.push(pp::cleared_enabled(&s, &git_plan::names(&cleared_entries)));
    }
    let own = c
        .key
        .rsplit_once('@')
        .map(|(n, m)| format!("{m}/{n}"))
        .unwrap_or_default();
    let others: Vec<String> = others
        .into_iter()
        .filter(|c| !c.eq_ignore_ascii_case(&own))
        .map(shown_copy)
        .collect();
    if !others.is_empty() {
        notes.push(pp::copies_gone(&git_plan::names(&others)));
    }
    let said_latest = out
        .stdout
        .to_ascii_lowercase()
        .contains("already at latest");
    // "Already at latest" keeps the version, but Copilot may replace the
    // plugin's files all the same (measured): what the folder holds now
    // decides whether anything changed.
    let kind = if said_latest {
        let after = folder_contents(&fs, &dir, FOLDER_LIMITS);
        match (&before.contents, &after) {
            (Some(b), Some(a)) => {
                let changed = contents_changed(b, a);
                if changed.is_empty() {
                    notes.push(pp::contents_same());
                    OutcomeKind::UpToDate
                } else {
                    let list: Vec<String> = changed.iter().map(|p| line(p, MAX_NAME)).collect();
                    notes.push(pp::contents_replaced(&git_plan::names(&list)));
                    OutcomeKind::Updated
                }
            }
            _ => {
                notes.push(pp::contents_unknown());
                OutcomeKind::UpToDate
            }
        }
    } else {
        OutcomeKind::Updated
    };
    run_dir_note(paths, &mut notes);
    Ok(Verified {
        notes,
        outcome: Some(UpdateOutcome {
            kind,
            from: before.version.clone(),
            to: Some(version),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn network_paths_are_recognised() {
        for p in [
            r"\\server\share\mk",
            "//server/share/mk",
            r"\\?\UNC\server\share\mk",
            r"\\.\pipe\x",
            r"\\.\C:\x",
            r"\\?\GLOBALROOT\Device\x",
        ] {
            assert!(is_network_path(p), "{p}");
        }
        for p in [r"C:\data\.codex\m", r"\\?\C:\data\m", "/srv/data/m", "C:/x"] {
            assert!(!is_network_path(p), "{p}");
        }
    }

    fn copy(root: &Path, json: Value) -> MarketCopy {
        MarketCopy {
            name: "m".into(),
            root: root.to_path_buf(),
            file: root.join(".claude-plugin/marketplace.json"),
            json,
            at: None,
            date: None,
        }
    }

    #[test]
    fn relative_sources_stay_in_the_copy() {
        let root = PathBuf::from(r"C:\copy");
        let c = copy(&root, json!({}));
        assert_eq!(
            source_dirs(&c, "./plugins/x"),
            [root.join("plugins").join("x")]
        );
        assert_eq!(
            source_dirs(&c, "plugins/x/"),
            [root.join("plugins").join("x")]
        );
        assert_eq!(source_dirs(&c, "./"), std::slice::from_ref(&root));
        assert!(source_dirs(&c, "../../etc").is_empty());
        assert!(source_dirs(&c, "/abs").is_empty());
        assert!(source_dirs(&c, r"a\..\..\b").is_empty());
        let c = copy(&root, json!({"metadata": {"pluginRoot": "./plugins"}}));
        assert_eq!(
            source_dirs(&c, "x"),
            [root.join("plugins").join("x"), root.join("x")]
        );
        let c = copy(&root, json!({"metadata": {"pluginRoot": "../out"}}));
        assert_eq!(source_dirs(&c, "x"), [root.join("x")]);
    }

    #[test]
    fn iso_dates() {
        assert!(looks_iso("2026-01-01T00:00:00.000Z"));
        assert!(!looks_iso("yesterday"));
        assert!(!looks_iso("2026-01-01 00:00"));
        assert!(!looks_iso(&format!(
            "2026-01-01T00:00:00{}",
            "0".repeat(40)
        )));
    }

    #[test]
    fn the_hosts_of_sources() {
        let h = |v: Value| source_host(&v);
        assert_eq!(
            h(json!({"source": "github", "repo": "o/r"})),
            Ok(Some("github.com".into()))
        );
        assert_eq!(
            h(json!({"source": "git", "url": "https://u:TOKEN@git.example/o/r.git?x=1"})),
            Ok(Some("git.example".into()))
        );
        assert_eq!(
            h(json!({"source": "url", "url": "file:///C:/m/repo"})),
            Ok(None)
        );
        assert_eq!(h(json!({"source": "directory", "path": "C:/m"})), Ok(None));
        assert_eq!(
            h(json!({"source": "npm", "package": "@o/p"})),
            Ok(Some("registry.npmjs.org".into()))
        );
        assert_eq!(
            h(json!({"source": "npm", "package": "p", "registry": "https://npm.example/"})),
            Ok(Some("npm.example".into()))
        );
        assert_eq!(h(json!({"source": "git"})), Err(()));
        assert_eq!(h(json!({"source": "archive", "url": "x"})), Err(()));
    }

    /// Where the CLI connects: one row per host and reason (Copilot's `gh`
    /// is not lost behind a GitHub marketplace), the server of a folder
    /// marketplace on a share, the registry of the dependencies, and an
    /// unknown plugin source when the copy has no entry of the plugin.
    #[test]
    fn where_the_cli_connects() {
        let rows = |uses: &[NetworkUse]| -> Vec<(String, String)> {
            uses.iter()
                .map(|u| (u.host.clone(), u.what.en().to_string()))
                .collect()
        };
        let root = PathBuf::from(r"C:\copy");
        let listed = copy(
            &root,
            json!({"plugins": [{"name": "p", "source": "./plugins/p"}]}),
        );
        let none = PluginBrings::default();
        // Copilot, GitHub marketplace: the marketplace and `gh`, both.
        let github = json!({"source": "github", "repo": "o/m"});
        let (uses, unknown) =
            network_of(HarnessId::Copilot, Some(&github), "p", Some(&listed), &none);
        let r = rows(&uses);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(r.iter().all(|(h, _)| h == "github.com"), "{r:?}");
        assert!(r[1].1.contains("starts gh"), "{r:?}");
        assert!(!unknown);
        // Claude Code, a folder marketplace on a share (UNC, file://server,
        // and the same through `file`): the share's server.
        for src in [
            json!({"source": "directory", "path": r"\\fileserver\share\mkt"}),
            json!({"source": "directory", "path": "//fileserver/share/mkt"}),
            json!({"source": "file", "path": r"\\fileserver\share\mkt\marketplace.json"}),
            json!({"source": "file", "url": "file://fileserver/share/mkt/marketplace.json"}),
        ] {
            let (uses, _) = network_of(HarnessId::Claude, Some(&src), "p", Some(&listed), &none);
            let r = rows(&uses);
            assert_eq!(r[0].0, "fileserver", "{src}: {r:?}");
            assert!(r[0].1.contains("shared folder"), "{src}: {r:?}");
            assert_eq!(r.last().unwrap().0, "api.anthropic.com", "{src}: {r:?}");
        }
        // A folder on this computer: no row of its own.
        let here = json!({"source": "directory", "path": r"C:\Users\x\mkt"});
        let (uses, unknown) = network_of(HarnessId::Claude, Some(&here), "p", Some(&listed), &none);
        assert_eq!(rows(&uses).len(), 1, "{:?}", rows(&uses));
        assert!(!unknown);
        // The dependencies the version in the copy names.
        let deps = PluginBrings {
            known: true,
            dependencies: vec!["left-pad".into()],
            ..PluginBrings::default()
        };
        let (uses, _) = network_of(HarnessId::Claude, Some(&here), "p", Some(&listed), &deps);
        assert!(
            rows(&uses)
                .iter()
                .any(|(h, w)| h == "registry.npmjs.org" && w.contains("dependencies")),
            "{:?}",
            rows(&uses)
        );
        // No copy, or no entry of the plugin in it: the plugin's own
        // source is not known.
        let (_, unknown) = network_of(HarnessId::Claude, Some(&github), "p", None, &none);
        assert!(unknown);
        let (_, unknown) = network_of(
            HarnessId::Claude,
            Some(&github),
            "other",
            Some(&listed),
            &none,
        );
        assert!(unknown);
    }

    /// What a plugin folder holds, and the paths that differ; too many
    /// entries, too deep or too many bytes is "not known".
    #[test]
    fn what_a_plugin_folder_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let fs = SafeFs::new(&paths);
        let dir = tmp.path().join("plugin");
        std::fs::create_dir_all(dir.join("hooks")).unwrap();
        std::fs::write(dir.join("plugin.json"), "{}").unwrap();
        std::fs::write(dir.join("hooks/hooks.json"), "{}").unwrap();
        let before = folder_contents(&fs, &dir, FOLDER_LIMITS).unwrap();
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            ["hooks", "hooks/hooks.json", "plugin.json"]
        );
        std::fs::write(dir.join("hooks/hooks.json"), "{\"x\":1}").unwrap();
        std::fs::write(dir.join("evil.js"), "x").unwrap();
        std::fs::remove_file(dir.join("plugin.json")).unwrap();
        let after = folder_contents(&fs, &dir, FOLDER_LIMITS).unwrap();
        assert_eq!(
            contents_changed(&before, &after),
            ["evil.js", "hooks/hooks.json", "plugin.json"]
        );
        assert!(contents_changed(&after, &after).is_empty());
        let small = |entries, bytes, depth| FolderLimits {
            entries,
            bytes,
            depth,
        };
        assert!(folder_contents(&fs, &dir, small(2, 1 << 20, 16)).is_none());
        assert!(folder_contents(&fs, &dir, small(100, 3, 16)).is_none());
        assert!(folder_contents(&fs, &dir, small(100, 1 << 20, 1)).is_none());
        assert!(folder_contents(&fs, &tmp.path().join("missing"), FOLDER_LIMITS).is_none());
    }

    #[test]
    fn the_answer_is_the_last_line() {
        let out = "progress…\n{\"outcome\":\"ok\"}\n\n";
        assert_eq!(last_json(out), Some(json!({"outcome": "ok"})));
        assert_eq!(last_json("{\"a\":1}\nUpdated."), None);
        assert_eq!(last_json("[1]"), None);
        assert_eq!(last_json(""), None);
    }

    #[test]
    fn the_update_takes_no_approval() {
        assert_eq!(
            update_args(HarnessId::Claude, "p@m"),
            ["plugin", "update", "p@m", "--scope", "user", "--json"]
        );
        assert_eq!(
            update_args(HarnessId::Copilot, "p@m"),
            ["plugin", "update", "p@m"]
        );
    }

    #[test]
    fn what_may_come_in() {
        // Nothing read: acm cannot tell in advance (the screen says so).
        assert!(!PluginBrings::default().known);
        let (names, file) = field_names(&json!({"a": {}, "b": {}}));
        assert_eq!(
            (names, file),
            (vec!["a".to_string(), "b".to_string()], false)
        );
        assert_eq!(field_names(&json!("./.mcp.json")), (Vec::new(), true));
        assert_eq!(field_names(&json!(["x", {"name": "y"}, 3])).0, ["x", "y"]);
    }

    fn facts(version: Option<&str>, sha: Option<&str>) -> PluginFacts {
        PluginFacts {
            harness: HarnessId::Claude,
            key: "demo@market".into(),
            scope: Scope::User,
            version: version.map(str::to_string),
            git_commit_sha: sha.map(str::to_string),
            install_path: None,
            marketplace: Some("market".into()),
            from_directory: false,
        }
    }

    /// What a plugin brings is not read through a link inside its copy:
    /// not known for a linked place, its names unknown for a linked file
    /// the manifest names (P2-22).
    #[test]
    fn what_a_plugin_brings_is_not_read_through_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let paths = Paths::from_home(&home);
        let fs = SafeFs::new(&paths);
        let display = Display::new(&home);
        let root = home.join("copy");
        let dir = root.join("plugins").join("p");
        let outside = home.join("elsewhere");
        for d in [&dir, &outside] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(outside.join("hooks.json"), "{}").unwrap();
        std::fs::write(outside.join("servers.json"), r#"{"mcpServers":{"far":{}}}"#).unwrap();
        let offered = |manifest: Option<Value>| OfferedPlugin {
            dir: Some(dir.clone()),
            manifest,
            version: None,
        };
        let of = |o: &OfferedPlugin| brings_of(&fs, &display, &root, HarnessId::Claude, o);
        assert!(of(&offered(None)).known);

        // A file the manifest names, in a linked folder.
        junction::create(&outside, dir.join("conf")).unwrap();
        let named = of(&offered(Some(json!({"mcpServers": "./conf/servers.json"}))));
        assert!(named.known && named.mcp_unnamed, "{named:?}");
        assert!(named.mcp_servers.is_empty(), "{named:?}");

        // A default place that is a link: nothing is said to be known.
        junction::create(&outside, dir.join("hooks")).unwrap();
        assert_eq!(of(&offered(None)), PluginBrings::default());
    }

    #[test]
    fn what_a_record_says() {
        let f = facts(Some("1.0.0"), Some("abc"));
        assert_eq!(fingerprint(&f).as_deref(), Some("1.0.0@abc"));
        assert_eq!(
            fingerprint(&facts(Some("1.0.0"), None)).as_deref(),
            Some("1.0.0")
        );
        assert_eq!(fingerprint(&facts(None, Some("abc"))), None);
        let rec = |latest: Option<&str>, basis| PluginRecord {
            checked_at: "2026-11-29T00:00:00Z".into(),
            installed: fingerprint(&f),
            latest: latest.map(str::to_string),
            basis,
            copy_date: Some("2026-11-28T00:00:00Z".into()),
            error: None,
        };
        let v = view(&rec(Some("2.0.0"), Basis::LocalCopy), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        assert_eq!(v.latest.as_deref(), Some("2.0.0"));
        assert!(v.note.unwrap().en().contains("different version"));
        // An older version in the copy is a different one too.
        let v = view(&rec(Some("0.9.0"), Basis::LocalCopy), &f).unwrap();
        assert_eq!(v.state, UpdateState::Available);
        let v = view(&rec(Some("1.0.0"), Basis::LocalCopy), &f).unwrap();
        assert_eq!(v.state, UpdateState::Unchecked);
        assert!(v.note.unwrap().en().contains("same version"));
        let v = view(&rec(None, Basis::LocalCopy), &f).unwrap();
        assert_eq!(v.state, UpdateState::Unchecked);
        assert_eq!(v.note, Some(note::plugin_no_way()));
        let v = view(&rec(Some("1.0.0"), Basis::Cli), &f).unwrap();
        assert_eq!(v.state, UpdateState::Latest);
        // Installed again since (another commit or version): not laid over.
        assert_eq!(
            view(
                &rec(Some("2.0.0"), Basis::LocalCopy),
                &facts(Some("1.0.0"), Some("def"))
            ),
            None
        );
        assert_eq!(
            view(
                &rec(Some("2.0.0"), Basis::LocalCopy),
                &facts(Some("2.0.0"), Some("abc"))
            ),
            None
        );
    }
}
