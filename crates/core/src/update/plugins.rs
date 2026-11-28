//! Plugins of Claude Code and Copilot (P5).
//!
//! A check ([`check`]) compares the installed version with the one the
//! harness's local copy of the marketplace offers, without the network and
//! without starting a CLI:
//!
//! - [`marketplace_copy`] finds the copy: for Claude Code the
//!   `installLocation` of `known_marketplaces.json` (a clone, or the folder
//!   of a folder marketplace), for Copilot the newest copy of that name in
//!   its cache ([`copilot_copies`], which the marketplace listing uses too);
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
//! A plan (stage 3) runs the official CLI's `plugin update`
//! ([`crate::write::engine::Expect::PluginUpdate`]) in the empty
//! `~/.acm/run`; what it changes is checked afterwards and never undone by
//! acm. Those parts are not here yet.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::cli::RunOutput;
use crate::market::text::opt_line;
use crate::market::{iso, mtime_secs};
use crate::model::{Asset, AssetsResponse, HarnessId, PluginFacts, Scope, UpdateState};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::util::{Display, iso8601, mask_user_dirs};
use crate::text::update::note;
use crate::text::{Text, common};
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::names;
use super::state::{Basis, PluginRecord, Store};
use super::{CheckCtx, CheckPart, UpdateError, Verified};

/// What [`precheck`] found before a CLI's update, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginBefore {}

/// Largest marketplace file or plugin manifest read.
const MAX_LOCAL_BYTES: u64 = 16 * 1024 * 1024;

/// Longest version string kept.
const MAX_VERSION: usize = 80;

/// Where Copilot's copy of a marketplace keeps its `marketplace.json`.
pub const COPILOT_FILES: [&str; 2] = [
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
/// here: Copilot's CLI clears the copies of such a marketplace's plugins
/// on every command, so acm does not check or update them.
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

/// Every copy of a marketplace in Copilot's cache
/// (`marketplaces/<key>/` and `marketplaces/_pinned/<key>/`), one per name
/// (the newest `marketplace.json`), in the order of their names; with what
/// could not be read, in the order it was met.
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
    for dir in dirs {
        for rel in COPILOT_FILES {
            let f = dir.join(rel);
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
                    if newer {
                        copies.insert(
                            name.to_lowercase(),
                            MarketCopy {
                                name,
                                root: dir.clone(),
                                file: f,
                                json: v,
                                at,
                                date: at.and_then(iso),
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
/// The one place that decides where a copy is; the listing of
/// marketplaces reads Copilot's copies through [`copilot_copies`] too.
pub fn marketplace_copy(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    mkt: &str,
) -> Option<MarketCopy> {
    let display = Display::new(paths.home());
    let read = |p: &Path| read_json(fs, &display, p);
    let found = match harness {
        HarnessId::Claude => claude_copy(paths, &read, mkt),
        HarnessId::Copilot => {
            let (copies, notes) = copilot_copies(paths, &read);
            for n in notes {
                log::info!("Copilot の marketplace の写し: {}", n.ja());
            }
            Ok(copies
                .into_iter()
                .find(|c| c.name.to_lowercase() == mkt.to_lowercase()))
        }
        _ => Ok(None),
    };
    found.unwrap_or_else(|m| {
        log::info!("marketplace の写しを読めません: {}", m.ja());
        None
    })
}

/// Claude Code's copy of `mkt`: `installLocation` in
/// `known_marketplaces.json`, with its `.claude-plugin/marketplace.json`.
fn claude_copy(paths: &Paths, read: &ReadJson<'_>, mkt: &str) -> Result<Option<MarketCopy>, Text> {
    let known = read(&paths.claude_known_marketplaces())?;
    let Some(e) = known.as_ref().and_then(|v| v.get(mkt)) else {
        return Ok(None);
    };
    let Some(loc) = e.get("installLocation").and_then(Value::as_str) else {
        return Ok(None);
    };
    if is_network_path(loc) {
        log::info!(
            "marketplace「{mkt}」の写しはネットワーク上の場所にあるため読みません: {}",
            mask_user_dirs(loc)
        );
        return Ok(None);
    }
    let root = PathBuf::from(loc);
    if !root.is_absolute() {
        return Ok(None);
    }
    let file = root.join(".claude-plugin").join("marketplace.json");
    let Some(json) = read(&file)? else {
        return Ok(None);
    };
    let at = mtime_secs(&file);
    let date = e
        .get("lastUpdated")
        .and_then(Value::as_str)
        .filter(|d| looks_iso(d))
        .map(str::to_string)
        .or_else(|| at.and_then(iso));
    Ok(Some(MarketCopy {
        name: mkt.to_string(),
        root,
        file,
        json,
        at,
        date,
    }))
}

/// `YYYY-MM-DDTHH:MM…`, one short line.
fn looks_iso(s: &str) -> bool {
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
    let entry = plugins
        .iter()
        .find(|p| named(p, true))
        .or_else(|| plugins.iter().find(|p| named(p, false)))?;
    // Only a plugin in a folder of the marketplace has its version here.
    let Some(Value::String(rel)) = entry.get("source") else {
        return None;
    };
    let dirs = source_dirs(copy, rel);
    if dirs.is_empty() {
        // A folder outside the copy (or a name acm does not use).
        return None;
    }
    let mut manifest_version = None;
    'dirs: for dir in dirs {
        for m in manifests(harness, &dir) {
            match read_json(fs, display, &m) {
                Ok(Some(v)) => {
                    manifest_version = Some(version_of(v.get("version")));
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
    match harness {
        // The manifest's version first, then the entry's (Claude Code's own
        // order).
        HarnessId::Claude => manifest_version
            .flatten()
            .or_else(|| version_of(entry.get("version"))),
        _ => manifest_version.flatten(),
    }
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

/// A plan that updates the plugin `asset` with its official CLI. (Stage 3:
/// not yet.)
pub fn plan(
    _ctx: &CheckCtx<'_>,
    _scan: &AssetsResponse,
    _asset: &Asset,
) -> Result<Plan, UpdateError> {
    Err(UpdateError::not_updatable(super::not_yet()))
}

/// Right before the CLI runs: the installed record is as planned. (Stage
/// 3: not yet.)
pub fn precheck(_paths: &Paths, _cmd: &CliCommand) -> Result<PluginBefore, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}

/// After the CLI ran: its answer and the installed record. (Stage 3: not
/// yet.)
pub fn verify(
    _paths: &Paths,
    _cmd: &CliCommand,
    _out: &RunOutput,
    _before: &PluginBefore,
) -> Result<Verified, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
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
