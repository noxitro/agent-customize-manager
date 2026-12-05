//! The marketplaces each harness has (stage M), read from its files only:
//! no network, no program started, every file through [`SafeFs`], and
//! never Copilot's `config.json`.
//!
//! Two readers use [`read`]: the listing ([`super::load`]: the plugin
//! sources parse each manifest and fetch from GitHub only what has no
//! local copy, then fill the rows' state, plugin count and time) and the
//! plans of [`super::manage`] (which never use the network). The update
//! checks of plugins find a marketplace's copy through [`locate`].
//!
//! Where each harness keeps what:
//!
//! - Claude Code: `known_marketplaces.json` (what it fetched, with
//!   `installLocation`) and `extraKnownMarketplaces` of its
//!   `settings.json` (what is declared). The manifest's place depends on the
//!   kind of the source: `github` / `git` a clone (`<installLocation>/` plus
//!   the source's `path`, by default `.claude-plugin/marketplace.json`),
//!   `url` the `installLocation` file itself, `directory` and `file` the
//!   person's own folder or file, read where it is.
//! - Copilot: `extraKnownMarketplaces` of its `settings.json`, the default,
//!   and the copies in its cache ([`copilot_copies`]; a copy of a name
//!   nothing registers is shown as "copy only", as the registrations in
//!   `config.json` are not read). [`overlay_copilot`] lays Copilot's own
//!   list, when it was asked for, over them.
//! - Codex: `[marketplaces.<name>]` of `config.toml` (a folder, or a git
//!   clone under `$CODEX_HOME/.tmp/marketplaces/<name>`), the curated one
//!   Codex syncs to `$CODEX_HOME/.tmp/plugins`, and the personal one under
//!   `HOME` ([`codex_personal_root`]).
//!
//! In a copy a harness keeps (a clone or a download), a manifest reached
//! through a link below the copy is not read ([`through_link`]): the copy
//! holds whatever the repository holds. The person's own folders are read as
//! they are.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::model::{CliState, HarnessId};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize};
use crate::scan::mcp::{drive_is_network, mask_url};
use crate::scan::util::{Display, asset_id, mask_user_dirs, strip_verbatim};
use crate::text::{Text, common};
use crate::update::names;
use crate::update::plugins::{
    COPILOT_FILES, MarketCopy, copilot_copies, copilot_freshness, is_copilot_directory_source,
    is_network_path, looks_iso, read_json, read_settings,
};

use super::installed::{self, copilot_enabled};
use super::manage::{self, source};
use super::model::{
    AutoUpdate, FetchedBasis, InstalledCount, MarketFacts, MarketSourceKind, Marketplace,
    MarketplaceLayer, MarketplaceSource, MarketplaceState,
};
use super::text::{self, MAX_NAME};
use super::{iso, mtime_secs};

/// Copilot's default marketplace.
pub const COPILOT_DEFAULT: (&str, &str) = ("awesome-copilot", "github/awesome-copilot");

/// Claude Code's built-in directory.
pub const CLAUDE_DIRECTORY: &str = "anthropic-plugin-directory";

/// Claude Code's official marketplace.
const CLAUDE_OFFICIAL: (&str, &str) = (
    "claude-plugins-official",
    "anthropics/claude-plugins-official",
);

/// Anthropic's marketplaces that Claude Code updates unless told otherwise
/// (the reserved names of its marketplace reference; its plugin loading
/// reference leaves out `knowledge-work-plugins` and `first-party-plugins`).
const CLAUDE_AUTO_UPDATED: [&str; 12] = [
    "claude-code-marketplace",
    "claude-code-plugins",
    "claude-plugins-official",
    "anthropic-marketplace",
    "anthropic-plugins",
    "agent-skills",
    "anthropic-agent-skills",
    "life-sciences",
    "claude-for-legal",
    "claude-for-financial-services",
    "financial-services-plugins",
    "claude-tag-plugins",
];

/// Where Claude Code's marketplace keeps its manifest.
const CLAUDE_FILE: &str = ".claude-plugin/marketplace.json";

/// Where Codex looks for a marketplace's manifest, in its order
/// (`codex-rs/core-plugins/src/marketplace.rs` of openai/codex main).
pub const CODEX_FILES: [&str; 4] = [
    ".agents/plugins/marketplace.json",
    ".agents/plugins/api_marketplace.json",
    ".claude-plugin/marketplace.json",
    ".cursor-plugin/marketplace.json",
];

/// Longest shown source kept.
const MAX_SHOWN: usize = 400;

/// What [`read`] found for one harness.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessCatalogs {
    pub rows: Vec<CatalogRead>,
    /// Notes about the harness as a whole (what acm cannot list there).
    pub notes: Vec<Text>,
    /// What could not be read about the harness as a whole: the listing is
    /// not complete without it.
    pub failures: Vec<Text>,
}

impl HarnessCatalogs {
    /// The rows alone, each with what is said about it (for the readers that
    /// do not list: the plans, Copilot's own list).
    pub fn into_rows(self) -> Vec<Marketplace> {
        self.rows.into_iter().map(CatalogRead::into_row).collect()
    }
}

/// One thing to say about a marketplace, in the source's messages as well as
/// in its row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    pub text: Text,
    /// The sentence is whole (it names its file or marketplace itself): the
    /// source takes it as it is, not behind the marketplace's name.
    pub whole: bool,
    /// The source is not complete without what it is about.
    pub fails: bool,
}

/// One marketplace as its files say it, before the listing reads its
/// manifest or fetches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRead {
    /// The row, up to the fields the listing fills (a fetched one's state,
    /// plugins, owner and time).
    pub row: Marketplace,
    /// The manifest read from a local copy (its `plugins` is a list), and
    /// where it is.
    pub manifest: Option<(Value, PathBuf)>,
    /// A GitHub marketplace with no local copy: what to fetch.
    pub fetch: Option<CatalogFetch>,
    /// What to say about it (not yet in the row's messages).
    pub says: Vec<Say>,
    /// Its repository on GitHub, for the links of its listings.
    pub repo: Option<String>,
    /// The copy the harness keeps, when the manifest is in one: nothing in
    /// it is read through a link.
    pub copy: Option<PathBuf>,
}

impl CatalogRead {
    fn new(row: Marketplace) -> Self {
        CatalogRead {
            row,
            manifest: None,
            fetch: None,
            says: Vec::new(),
            repo: None,
            copy: None,
        }
    }

    /// The row with what is said about it.
    pub fn into_row(self) -> Marketplace {
        let mut row = self.row;
        row.messages.extend(self.says.into_iter().map(|s| s.text));
        row
    }

    fn say(&mut self, text: Text, whole: bool, fails: bool) {
        self.says.push(Say { text, whole, fails });
    }

    /// A failure said behind the marketplace's name.
    fn fail(&mut self, state: MarketplaceState, text: Text) {
        self.row.state = state;
        self.say(text, false, true);
    }

    /// A failure whose sentence names its file or marketplace itself.
    fn fail_whole(&mut self, state: MarketplaceState, text: Text) {
        self.row.state = state;
        self.say(text, true, true);
    }

    /// Takes the manifest `v` of `file`: the row's plugins and owner, or why
    /// it is not one (`where_` names it then, else the marketplace does).
    fn take(&mut self, v: Value, file: PathBuf, where_: Option<String>) {
        self.row.facts.manifest = Some(file.clone());
        if fill_from(&mut self.row, &v) {
            self.manifest = Some((v, file));
        } else {
            match where_ {
                Some(w) => self.fail_whole(MarketplaceState::Invalid, shape_error(&w)),
                None => self.fail(MarketplaceState::Invalid, shape_why()),
            }
        }
    }

    /// The row's time: the modification time of `file`.
    fn copy_time(&mut self, file: &Path) {
        self.row.fetched_at = mtime_secs(file).and_then(iso);
        self.row.fetched_basis = self
            .row
            .fetched_at
            .is_some()
            .then_some(FetchedBasis::CopyTime);
    }

    fn refuse(&mut self, reason: Text) {
        self.row.removable = false;
        self.row.reason = Some(reason);
    }
}

/// Where the listing fetches a marketplace with no local copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFetch {
    /// `owner/repo`
    pub repo: String,
    /// The paths of the manifest in the repository, in the harness's order.
    pub candidates: Vec<String>,
}

/// One entry of Copilot's own list (`copilot plugin marketplace list
/// --json`, asked for; parsed by [`super::manage::copilot`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotListed {
    /// Never translated.
    pub name: String,
    /// The source as Copilot shows it (`GitHub: …`, `URL: …`, `Local: …`),
    /// already masked (`mask_url`, `~` paths).
    pub source: String,
    pub is_default: bool,
}

/// The stable id of a row: `asset_id("mkt", "<harness>|<name in lower
/// case>")`. Two names that differ in case only share it, so [`read`] gives
/// the later row another one (and neither is removed).
pub fn row_id(harness: HarnessId, name: &str) -> String {
    asset_id(
        "mkt",
        &format!("{}|{}", harness.as_str(), name.to_lowercase()),
    )
}

/// Whether acm passes `name` to the CLI of `harness`: ASCII letters,
/// digits, `.`, `_` and `-` (Codex: no `.`), starting with a letter or a
/// digit, without `..`, at most 64 characters.
pub fn cli_name_ok(harness: HarnessId, name: &str) -> bool {
    let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let dot = harness != HarnessId::Codex;
    (1..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|c| plain(c) || (dot && c == b'.'))
        && !name.contains("..")
}

/// `true` for a location acm does not open: a network or device path, or a
/// drive letter mapped to a share.
fn on_network(path: &str) -> bool {
    if is_network_path(path) {
        return true;
    }
    let plain = strip_verbatim(path.trim());
    let b = plain.as_bytes();
    b.len() >= 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && drive_is_network(b[0].to_ascii_uppercase())
}

/// `true` when `file`, a path below the copy `root`, is reached through a
/// link (a symbolic link or a junction) inside the copy, the file itself
/// included. The root may be a link of its own.
pub(crate) fn through_link(root: &Path, file: &Path) -> bool {
    let Ok(rel) = file.strip_prefix(root) else {
        return true;
    };
    let mut at = root.to_path_buf();
    for part in rel.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

/// Why a file of a copy is not read through a link (`p`: `~` form).
pub(crate) fn linked(p: &str) -> Text {
    crate::text!(
        "{p} は読みません(写しの中のリンクを通るため)",
        "acm does not read {p} (it is reached through a link inside the copy)",
        p = p,
    )
}

/// A manifest that is not one.
pub(super) fn shape_why() -> Text {
    crate::text!(
        "marketplace.json の形式が想定と違います",
        "marketplace.json is not in a form acm knows"
    )
}

fn shape_error(where_: &str) -> Text {
    crate::text!(
        "{where_}: marketplace.json の形式が想定と違います",
        "{where_}: marketplace.json is not in a form acm knows",
        where_ = where_,
    )
}

fn network_why() -> Text {
    crate::text!(
        "ネットワーク上の場所にあるため読みません(切断中に待たされるおそれがあるため)",
        "acm does not read it, as it is on a network location (acm could hang while the location is disconnected)"
    )
}

fn no_copy_why() -> Text {
    crate::text!(
        "手元に写しが無く、GitHub の場所も分かりません",
        "There is no copy on this PC, and its repository on GitHub is not known"
    )
}

fn missing_why() -> Text {
    crate::text!(
        "marketplace.json が見つかりません",
        "marketplace.json was not found"
    )
}

fn no_source_why() -> Text {
    crate::text!("場所(source)がありません", "It has no location (source)")
}

fn name_reason() -> Text {
    crate::text!(
        "名前に acm が CLI へ渡さない文字があるため、acm では削除しません",
        "acm does not remove it because its name has characters acm does not pass to the CLI"
    )
}

fn default_reason(harness: HarnessId) -> Text {
    match harness {
        HarnessId::Codex => crate::text!(
            "Codex が自分で同期する既定の marketplace のため、削除できません",
            "It cannot be removed because it is the default marketplace Codex syncs on its own"
        ),
        _ => crate::text!(
            "Copilot の既定の marketplace は削除できません",
            "Copilot’s default marketplace cannot be removed"
        ),
    }
}

/// The owner, the number of plugins and the state a manifest gives a row;
/// `false` when its `plugins` is not a list.
fn fill_from(row: &mut Marketplace, v: &Value) -> bool {
    row.owner = text::opt_line(
        v.get("owner")
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str),
        MAX_NAME,
    );
    match v.get("plugins").and_then(Value::as_array) {
        Some(p) => {
            row.plugins = Some(u32::try_from(p.len()).unwrap_or(u32::MAX));
            row.state = MarketplaceState::Ok;
            true
        }
        None => {
            row.plugins = None;
            row.state = MarketplaceState::Invalid;
            false
        }
    }
}

/// Fills a row from a manifest acm fetched; `false` when it is not one.
pub(super) fn fill_fetched(row: &mut Marketplace, v: &Value) -> bool {
    fill_from(row, v)
}

/// What a lookup of a manifest found.
enum Local {
    Found(Value),
    Missing,
    /// It could not be read (why, naming the file).
    Unreadable(Text),
    /// It is reached through a link inside a copy.
    Linked(Text),
}

fn str_of<'v>(v: Option<&'v Value>, key: &str) -> Option<&'v str> {
    v.and_then(|v| v.get(key)).and_then(Value::as_str)
}

fn absolute(path: Option<&str>) -> Option<PathBuf> {
    path.map(PathBuf::from).filter(|p| p.is_absolute())
}

fn github_of(source: Option<&Value>) -> Option<String> {
    str_of(source, "repo")
        .filter(|r| text::is_owner_repo(r))
        .map(str::to_string)
        .or_else(|| str_of(source, "url").and_then(text::github_repo_of))
}

/// The paths inside the repository a source names (never translated).
fn sub_of(parts: impl IntoIterator<Item = String>) -> Option<String> {
    let joined = parts.into_iter().collect::<Vec<_>>().join(", ");
    text::opt_line(Some(&joined), MAX_SHOWN)
}

fn url_shown(url: &str) -> String {
    text::line(&mask_url(url), MAX_SHOWN)
}

fn source_of(kind: MarketSourceKind, shown: String) -> MarketplaceSource {
    MarketplaceSource {
        kind,
        shown,
        git_ref: None,
        sub: None,
    }
}

/// A row before anything of its manifest is known.
fn new_row(
    harness: HarnessId,
    key: &str,
    source: MarketplaceSource,
    layer: MarketplaceLayer,
    installed: InstalledCount,
) -> Marketplace {
    let name = text::line(key, MAX_NAME);
    Marketplace {
        id: row_id(harness, &name),
        harness,
        source,
        plugins: None,
        installed,
        owner: None,
        state: MarketplaceState::NotFetched,
        fetched_at: None,
        fetched_basis: None,
        default: false,
        auto_update: None,
        layer,
        cli_listed: None,
        removable: false,
        reason: None,
        manual: None,
        messages: Vec::new(),
        facts: MarketFacts {
            key: key.to_string(),
            ..MarketFacts::default()
        },
        name,
    }
}

struct Reader<'a> {
    paths: &'a Paths,
    fs: &'a SafeFs,
    display: Display,
    counts: HashMap<(HarnessId, String), InstalledCount>,
}

impl<'a> Reader<'a> {
    fn new(
        paths: &'a Paths,
        fs: &'a SafeFs,
        counts: HashMap<(HarnessId, String), InstalledCount>,
    ) -> Self {
        Reader {
            paths,
            fs,
            display: Display::new(paths.home()),
            counts,
        }
    }

    fn json(&self, p: &Path) -> Result<Option<Value>, Text> {
        read_json(self.fs, &self.display, p)
    }

    /// A settings file, comments allowed.
    fn settings(&self, p: &Path) -> Result<Option<Value>, Text> {
        read_settings(self.fs, &self.display, p)
    }

    /// `p` for the person: the `~` form, user folder names hidden.
    fn shown(&self, p: &Path) -> String {
        text::line(&mask_user_dirs(&self.display.path(p)), MAX_SHOWN)
    }

    /// The manifest at `file`; `copy` is the copy it must be in without a
    /// link.
    fn manifest(&self, copy: Option<&Path>, file: &Path) -> Local {
        if copy.is_some_and(|root| through_link(root, file)) {
            return Local::Linked(linked(&self.display.path(file)));
        }
        match self.json(file) {
            Ok(Some(v)) => Local::Found(v),
            Ok(None) => Local::Missing,
            Err(e) => Local::Unreadable(e),
        }
    }

    /// The first of `candidates` under `dir` that is there, and its path.
    fn first(&self, copy: Option<&Path>, dir: &Path, candidates: &[&str]) -> (Local, PathBuf) {
        for rel in candidates {
            let file = dir.join(rel);
            match self.manifest(copy, &file) {
                Local::Missing => {}
                found => return (found, file),
            }
        }
        (Local::Missing, dir.to_path_buf())
    }

    fn row(
        &self,
        harness: HarnessId,
        key: &str,
        source: MarketplaceSource,
        layer: MarketplaceLayer,
    ) -> Marketplace {
        let installed = self
            .counts
            .get(&(harness, key.to_lowercase()))
            .copied()
            .unwrap_or_default();
        new_row(harness, key, source, layer, installed)
    }

    /// How to add `input` again, when it passes the input check.
    fn readd(
        &self,
        harness: HarnessId,
        input: Option<&str>,
        git_ref: Option<&str>,
    ) -> Option<manage::Readd> {
        let input = strip_verbatim(input?);
        source::parse(self.paths, self.fs, harness, &input, git_ref)
            .ok()
            .map(|spec| manage::Readd::of(harness, &spec))
    }
}

/// The marketplaces of `harness`, from its files (see the module docs).
pub fn read(paths: &Paths, fs: &SafeFs, harness: HarnessId) -> HarnessCatalogs {
    let r = Reader::new(paths, fs, installed::counts(paths, fs));
    let mut out = match harness {
        HarnessId::Claude => claude(&r),
        HarnessId::Copilot => copilot(&r),
        HarnessId::Codex => codex(&r, &|var| std::env::var_os(var)),
        _ => HarnessCatalogs::default(),
    };
    let mut rows: Vec<&mut Marketplace> = out.rows.iter_mut().map(|c| &mut c.row).collect();
    settle(&mut rows);
    out
}

/// Names that differ in case only cannot be told apart: neither
/// registration is removed, and each row gets an id of its own.
fn settle(rows: &mut [&mut Marketplace]) {
    use MarketplaceLayer::{CliOnly, DeclaredOnly, KnownOnly, User};
    let registered = |m: &Marketplace| matches!(m.layer, User | KnownOnly | DeclaredOnly | CliOnly);
    let mut names: HashMap<String, usize> = HashMap::new();
    for m in rows.iter().filter(|m| registered(m)) {
        *names.entry(m.name.to_lowercase()).or_default() += 1;
    }
    let mut ids = HashSet::new();
    for m in rows.iter_mut() {
        if registered(m) && names.get(&m.name.to_lowercase()).is_some_and(|n| *n > 1) {
            m.removable = false;
            m.manual = None;
            m.reason = Some(crate::text!(
                "大文字と小文字だけが違う名前がほかにあるため、acm では削除しません",
                "acm does not remove it because another name differs from it only in letter case"
            ));
        }
        let mut n = 1;
        while !ids.insert(m.id.clone()) {
            n += 1;
            m.id = asset_id(
                "mkt",
                &format!("{}|{}|{n}", m.harness.as_str(), m.name.to_lowercase()),
            );
        }
    }
}

// ---- Claude Code --------------------------------------------------------------

/// `extraKnownMarketplaces` of a settings value.
fn extra_of(settings: Option<Value>) -> Map<String, Value> {
    match settings.and_then(|mut v| v.get_mut("extraKnownMarketplaces").map(Value::take)) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Whether the records a removal is checked against could be read.
struct ClaudeRecords {
    settings_ok: bool,
    installed_ok: bool,
}

fn claude(r: &Reader<'_>) -> HarnessCatalogs {
    let mut out = HarnessCatalogs::default();
    let known = match r.json(&r.paths.claude_known_marketplaces()) {
        Ok(v) => v,
        Err(e) => {
            out.failures.push(e);
            return out;
        }
    };
    let missing = known.is_none();
    let known = match known {
        None => Map::new(),
        Some(Value::Object(m)) => m,
        Some(_) => {
            out.failures.push(shape_error("known_marketplaces.json"));
            return out;
        }
    };
    let (declared, settings_ok) = match r.settings(&r.paths.claude_settings()) {
        Ok(v) => (extra_of(v), true),
        Err(e) => {
            out.notes.push(e);
            (Map::new(), false)
        }
    };
    let installed_ok = match r.json(&r.paths.claude_installed_plugins()) {
        Ok(None) => true,
        Ok(Some(v)) => v.get("plugins").is_some_and(Value::is_object),
        Err(_) => false,
    };
    let records = ClaudeRecords {
        settings_ok,
        installed_ok,
    };
    if missing && declared.is_empty() {
        out.notes.push(crate::text!(
            "Claude Code に登録された marketplace はありません",
            "No marketplace is registered in Claude Code"
        ));
    }
    for (alias, entry) in &known {
        let mut c = claude_known(r, alias, entry, declared.get(alias));
        claude_removal(&mut c, &records);
        out.rows.push(c);
    }
    for (alias, entry) in &declared {
        if !known.contains_key(alias) {
            out.rows.push(claude_declared(r, alias, entry));
        }
    }
    if let Some(c) = claude_directory(r, &out.rows) {
        out.rows.push(c);
    }
    if r.paths.claude_known_marketplaces_claudeai().is_file() {
        out.notes.push(crate::text!(
            "claude.ai から同期した marketplace があります。acm はまだ読みません(ファイルの形を確かめていないため)",
            "There are marketplaces synced from claude.ai. acm does not read them yet (it has not checked the form of their file)"
        ));
    }
    out
}

/// A Claude Code `source` for the person.
fn claude_source(
    r: &Reader<'_>,
    source: Option<&Value>,
    install: Option<&str>,
) -> MarketplaceSource {
    use MarketSourceKind as K;
    let kind = str_of(source, "source");
    let path = str_of(source, "path");
    let url = str_of(source, "url");
    let repo = str_of(source, "repo");
    let shown_path = |p: Option<&str>| p.map(|p| r.shown(Path::new(p))).unwrap_or_default();
    let mut out = match kind {
        Some("github") => source_of(K::Github, text::line(repo.unwrap_or(""), MAX_SHOWN)),
        Some("git") => source_of(K::Git, url_shown(url.unwrap_or(""))),
        Some("url") => source_of(K::Url, url_shown(url.unwrap_or(""))),
        Some("directory") => source_of(K::Directory, shown_path(path.or(install))),
        Some("file") => source_of(K::File, shown_path(path)),
        Some("claudeai") => source_of(K::Claudeai, "claudeai".into()),
        Some(other) => source_of(K::Unknown, text::line(other, 80)),
        None => source_of(
            K::Unknown,
            repo.map(|v| text::line(v, MAX_SHOWN))
                .or_else(|| url.map(url_shown))
                .unwrap_or_else(|| shown_path(install)),
        ),
    };
    out.git_ref = text::opt_line(str_of(source, "ref"), MAX_NAME);
    if matches!(kind, Some("github" | "git")) {
        let sparse = source
            .and_then(|s| s.get("sparsePaths"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string);
        out.sub = sub_of(path.map(str::to_string).into_iter().chain(sparse));
    }
    out
}

/// The declaration's `autoUpdate`, then the record's, then the default of
/// the official names.
fn claude_auto_update(
    name: &str,
    declared: Option<&Value>,
    known: Option<&Value>,
) -> Option<AutoUpdate> {
    let set = |v: Option<&Value>| v.and_then(|v| v.get("autoUpdate")).and_then(Value::as_bool);
    match set(declared).or_else(|| set(known)) {
        Some(on) => on.then_some(AutoUpdate::Explicit),
        None => CLAUDE_AUTO_UPDATED
            .contains(&name)
            .then_some(AutoUpdate::OfficialDefault),
    }
}

fn is_official(name: &str, repo: Option<&str>) -> bool {
    name == CLAUDE_OFFICIAL.0 && repo.is_some_and(|r| r.eq_ignore_ascii_case(CLAUDE_OFFICIAL.1))
}

/// A marketplace of `known_marketplaces.json`.
fn claude_known(
    r: &Reader<'_>,
    alias: &str,
    entry: &Value,
    declared: Option<&Value>,
) -> CatalogRead {
    let src = entry.get("source");
    let install = entry.get("installLocation").and_then(Value::as_str);
    let layer = if declared.is_some() {
        MarketplaceLayer::User
    } else {
        MarketplaceLayer::KnownOnly
    };
    let source = claude_source(r, src, install);
    let mut c = CatalogRead::new(r.row(HarnessId::Claude, alias, source, layer));
    c.repo = github_of(src);
    c.row.default = is_official(alias, c.repo.as_deref());
    c.row.auto_update = claude_auto_update(alias, declared, Some(entry));
    c.row
        .facts
        .records
        .push(r.paths.claude_known_marketplaces());
    if declared.is_some() {
        c.row.facts.records.push(r.paths.claude_settings());
    }
    let arg = match str_of(src, "source") {
        Some("github") => str_of(src, "repo"),
        Some("git" | "url") => str_of(src, "url"),
        Some("directory" | "file") => str_of(src, "path"),
        _ => None,
    };
    c.row.facts.readd = r.readd(HarnessId::Claude, arg, str_of(src, "ref"));
    // The copy the CLI takes away with the registration.
    let copies = r.paths.claude_dir().join("plugins").join("marketplaces");
    if let Some(l) = absolute(install.filter(|l| !on_network(l)))
        && names::inside(&copies, &l)
    {
        c.row.facts.gone.push(l);
    }
    claude_manifest(r, &mut c, entry);
    // Claude Code's record of when it last brought its copy up to date.
    let recorded = entry
        .get("lastUpdated")
        .and_then(Value::as_str)
        .filter(|d| looks_iso(d));
    if c.row.fetched_basis != Some(FetchedBasis::InPlace)
        && let Some(d) = recorded
    {
        c.row.fetched_at = Some(d.to_string());
        c.row.fetched_basis = Some(FetchedBasis::Recorded);
    }
    c
}

/// Reads the manifest of a marketplace of `known_marketplaces.json` where
/// its kind keeps it.
fn claude_manifest(r: &Reader<'_>, c: &mut CatalogRead, entry: &Value) {
    use MarketplaceState as S;
    let src = entry.get("source");
    let kind = str_of(src, "source");
    let path = str_of(src, "path");
    let install = entry.get("installLocation").and_then(Value::as_str);
    // A folder or a file of the person's own.
    let own = matches!(kind, Some("directory" | "file")) && path.is_some();
    if (own && path.is_some_and(on_network)) || install.is_some_and(on_network) {
        c.fail(S::NetworkPath, network_why());
        return;
    }
    let install = absolute(install);
    match kind {
        Some("directory") if own => {
            c.row.fetched_basis = Some(FetchedBasis::InPlace);
            let dir = absolute(path);
            let mut tried: Vec<&PathBuf> = dir.iter().collect();
            tried.extend(install.iter().filter(|l| Some(*l) != dir.as_ref()));
            for d in tried {
                let file = d.join(CLAUDE_FILE);
                match r.manifest(None, &file) {
                    Local::Found(v) => {
                        c.row.facts.root = Some(d.clone());
                        c.take(v, file, None);
                        return;
                    }
                    Local::Missing => {}
                    Local::Unreadable(e) | Local::Linked(e) => {
                        c.fail_whole(S::Invalid, e);
                        return;
                    }
                }
            }
            c.fail(S::Missing, missing_why());
        }
        Some("file") if own => {
            c.row.fetched_basis = Some(FetchedBasis::InPlace);
            let Some(file) = absolute(path) else {
                c.fail(S::Missing, missing_why());
                return;
            };
            match r.manifest(None, &file) {
                Local::Found(v) => {
                    // The marketplace's root is two folders above the file.
                    c.row.facts.root = file.parent().map(|p| p.parent().unwrap_or(p).to_path_buf());
                    c.take(v, file, None);
                }
                Local::Missing => c.fail(S::Missing, missing_why()),
                Local::Unreadable(e) | Local::Linked(e) => c.fail_whole(S::Invalid, e),
            }
        }
        // A downloaded `marketplace.json`: `installLocation` is the file.
        Some("url") => {
            let found = match &install {
                Some(f) => r.manifest(f.parent(), f),
                None => Local::Missing,
            };
            match (found, install) {
                (Local::Found(v), Some(file)) => {
                    c.row.facts.root = Some(file.clone());
                    c.copy_time(&file);
                    c.take(v, file, None);
                }
                (Local::Unreadable(e) | Local::Linked(e), _) => c.fail_whole(S::Invalid, e),
                _ => c.fail(S::NotFetched, no_copy_why()),
            }
        }
        // A clone (`github`, `git`), and an entry that does not say.
        None | Some("github" | "git" | "directory" | "file") => {
            let remote = matches!(kind, Some("github" | "git"));
            let clone = !matches!(kind, Some("directory" | "file"));
            // The source's own path inside the repository.
            let rel = path
                .filter(|p| remote && super::plugins::is_inner(p))
                .map(|p| p.trim_start_matches("./"))
                .unwrap_or(CLAUDE_FILE);
            let (found, file) = match &install {
                Some(l) => {
                    let file = l.join(rel);
                    (r.manifest(clone.then_some(l.as_path()), &file), file)
                }
                None => (Local::Missing, PathBuf::new()),
            };
            let fetch = c.repo.clone().filter(|_| clone).map(|repo| CatalogFetch {
                repo,
                candidates: vec![rel.to_string()],
            });
            match (found, install) {
                (Local::Found(v), Some(l)) => {
                    // Relative plugin sources start at the marketplace's
                    // root: the folder above the manifest's, in the copy.
                    let root = file
                        .parent()
                        .and_then(Path::parent)
                        .filter(|p| p.starts_with(&l))
                        .unwrap_or(&l);
                    c.row.facts.root = Some(root.to_path_buf());
                    c.copy = clone.then(|| l.clone());
                    c.copy_time(&file);
                    c.take(v, file, None);
                }
                (Local::Linked(e), _) => c.fail_whole(S::Invalid, e),
                // No copy on disk (or one that cannot be read): the
                // repository on GitHub.
                _ if fetch.is_some() => c.fetch = fetch,
                (Local::Unreadable(e), _) => c.fail_whole(S::Invalid, e),
                (_, install) => {
                    let there = install.is_some_and(|l| l.is_dir());
                    let state = if remote && !there {
                        S::NotFetched
                    } else {
                        S::Missing
                    };
                    c.fail(state, no_copy_why());
                }
            }
        }
        Some(other) => {
            c.row.state = S::Unsupported;
            c.say(
                crate::text!(
                    "種類「{ty}」の marketplace は、acm では読みません",
                    "acm does not read a marketplace of type “{ty}”",
                    ty = text::line(other, 40),
                ),
                false,
                false,
            );
        }
    }
}

/// A command for the person: `claude plugin marketplace <verb>` from acm's
/// empty folder, where no project's settings are in reach.
fn claude_manual(verb: &str, name: &str) -> String {
    format!(
        "Push-Location $HOME\\.acm\\run; claude plugin marketplace {verb} -- {name}; Pop-Location"
    )
}

/// Whether acm removes a marketplace Claude Code has fetched.
fn claude_removal(c: &mut CatalogRead, records: &ClaudeRecords) {
    let name = c.row.facts.key.clone();
    if !cli_name_ok(HarnessId::Claude, &name) {
        c.refuse(name_reason());
    } else if !records.settings_ok {
        c.refuse(crate::text!(
            "Claude Code の設定(settings.json)を読めないため、acm では削除しません",
            "acm does not remove it because it cannot read the Claude Code settings (settings.json)"
        ));
    } else if !records.installed_ok {
        c.refuse(crate::text!(
            "導入の記録(installed_plugins.json)を読めないため、acm では削除しません",
            "acm does not remove it because it cannot read the record of installed plugins (installed_plugins.json)"
        ));
    } else if c.row.installed.project + c.row.installed.local > 0 {
        c.refuse(crate::text!(
            "プロジェクトかローカルの範囲で入れたプラグインがあるため、acm では削除しません(CLI はそれらの記録も消します)",
            "acm does not remove it because some of its plugins are installed in a project or local scope (the CLI would remove those records too)"
        ));
        c.row.manual = Some(claude_manual("remove", &name));
        c.row.messages.push(crate::text!(
            "プロジェクトのフォルダーの中で打つと、そのプロジェクトの設定も消えます",
            "Run inside a project’s folder, the command also removes that project’s settings"
        ));
    } else {
        c.row.removable = true;
    }
}

/// A marketplace only `extraKnownMarketplaces` has: not fetched yet.
fn claude_declared(r: &Reader<'_>, alias: &str, entry: &Value) -> CatalogRead {
    let src = entry.get("source");
    let source = claude_source(r, src, None);
    let mut c = CatalogRead::new(r.row(
        HarnessId::Claude,
        alias,
        source,
        MarketplaceLayer::DeclaredOnly,
    ));
    c.repo = github_of(src);
    c.row.default = is_official(alias, c.repo.as_deref());
    c.row.auto_update = claude_auto_update(alias, Some(entry), None);
    c.row.facts.records.push(r.paths.claude_settings());
    c.refuse(crate::text!(
        "設定で宣言されているだけで、Claude Code はまだ取得していないため、CLI では削除できません",
        "It is only declared in the settings and Claude Code has not fetched it yet, so the CLI cannot remove it"
    ));
    c.say(
        crate::text!(
            "設定で宣言されているだけで、Claude Code はまだ取得していません。サインインが要るか、つながらない可能性があります",
            "It is only declared in the settings and Claude Code has not fetched it yet. It may need you to sign in, or it may be unreachable"
        ),
        false,
        false,
    );
    let place = format!(
        "~/.claude/settings.json extraKnownMarketplaces.{}",
        c.row.name
    );
    c.row.messages.push(crate::text!(
        "手で直す場所: {place}",
        "To change it yourself: {place}",
        place = place,
    ));
    c
}

/// Claude Code's built-in directory, when this version has it (its files are
/// there).
fn claude_directory(r: &Reader<'_>, rows: &[CatalogRead]) -> Option<CatalogRead> {
    let state = r.paths.claude_plugin_directory_state();
    let cache = r.paths.claude_plugin_directory_cache();
    if !(state.is_file() || cache.is_file())
        || rows
            .iter()
            .any(|c| c.row.name.eq_ignore_ascii_case(CLAUDE_DIRECTORY))
    {
        return None;
    }
    let source = source_of(MarketSourceKind::BuiltIn, CLAUDE_DIRECTORY.into());
    let mut c = CatalogRead::new(r.row(
        HarnessId::Claude,
        CLAUDE_DIRECTORY,
        source,
        MarketplaceLayer::BuiltIn,
    ));
    let off = match r.json(&state) {
        Ok(v) => v.and_then(|v| v.get("enabled").and_then(Value::as_bool)) == Some(false),
        Err(e) => {
            c.say(e, true, false);
            false
        }
    };
    c.row.state = if off {
        MarketplaceState::Off
    } else {
        MarketplaceState::Ok
    };
    if cache.is_file() {
        c.copy_time(&cache);
    }
    c.refuse(crate::text!(
        "Claude Code に組み込みの marketplace のため、acm では削除しません",
        "It is built into Claude Code, so acm does not remove it"
    ));
    c.row.manual = Some(claude_manual(
        if off { "add" } else { "remove" },
        CLAUDE_DIRECTORY,
    ));
    Some(c)
}

// ---- Copilot --------------------------------------------------------------------

/// Copilot's freshness record (by normalised folder, Unix seconds).
type Fresh = HashMap<String, u64>;

fn copilot(r: &Reader<'_>) -> HarnessCatalogs {
    let mut out = HarnessCatalogs::default();
    let extra = match r.settings(&r.paths.copilot_settings()) {
        Ok(v) => extra_of(v),
        Err(e) => {
            out.notes.push(e);
            Map::new()
        }
    };
    let read = |p: &Path| r.json(p);
    let (copies, notes) = copilot_copies(r.paths, &read);
    out.notes.extend(notes);
    let fresh = copilot_freshness(r.paths, &read);
    let copy_of = |name: &str| {
        let key = name.to_lowercase();
        copies.iter().find(|c| c.name.to_lowercase() == key)
    };

    // The default, which `settings.json` cannot change.
    let source = source_of(MarketSourceKind::Github, COPILOT_DEFAULT.1.into());
    let mut c = CatalogRead::new(r.row(
        HarnessId::Copilot,
        COPILOT_DEFAULT.0,
        source,
        MarketplaceLayer::Default,
    ));
    c.row.default = true;
    c.repo = Some(COPILOT_DEFAULT.1.to_string());
    c.refuse(default_reason(HarnessId::Copilot));
    copilot_remote(r, &mut c, copy_of(COPILOT_DEFAULT.0), &fresh);
    let mut taken = HashSet::from([COPILOT_DEFAULT.0.to_string()]);
    out.rows.push(c);

    for (alias, entry) in &extra {
        if alias.eq_ignore_ascii_case(COPILOT_DEFAULT.0) {
            continue;
        }
        let Some(src) = entry.get("source") else {
            continue;
        };
        taken.insert(alias.to_lowercase());
        out.rows
            .push(copilot_registered(r, alias, src, copy_of(alias), &fresh));
    }

    // Copies of names nothing registers.
    for copy in &copies {
        if taken.contains(&copy.name.to_lowercase()) {
            continue;
        }
        let source = source_of(MarketSourceKind::Unknown, r.shown(&copy.root));
        let mut c = CatalogRead::new(r.row(
            HarnessId::Copilot,
            &copy.name,
            source,
            MarketplaceLayer::CopyOnly,
        ));
        c.refuse(crate::text!(
            "写しはありますが、登録されているかは分かりません(acm は config.json を読みません)",
            "There is a copy, but acm cannot tell whether it is registered (acm does not read config.json)"
        ));
        copilot_take_copy(r, &mut c, copy, &fresh);
        out.rows.push(c);
    }
    out
}

/// A copy of Copilot's cache as the marketplace's manifest.
fn copilot_take_copy(r: &Reader<'_>, c: &mut CatalogRead, copy: &MarketCopy, fresh: &Fresh) {
    c.row.facts.root = Some(copy.root.clone());
    c.row.facts.gone.push(copy.root.clone());
    c.copy = Some(copy.root.clone());
    match fresh.get(&normalize(&copy.root)) {
        Some(at) => {
            c.row.fetched_at = iso(*at);
            c.row.fetched_basis = Some(FetchedBasis::Recorded);
        }
        None => c.copy_time(&copy.file),
    }
    let where_ = r.display.path(&copy.file);
    c.take(copy.json.clone(), copy.file.clone(), Some(where_));
}

/// A marketplace Copilot takes from elsewhere: its copy, else GitHub.
fn copilot_remote(r: &Reader<'_>, c: &mut CatalogRead, copy: Option<&MarketCopy>, fresh: &Fresh) {
    if let Some(copy) = copy {
        copilot_take_copy(r, c, copy, fresh);
        return;
    }
    match &c.repo {
        Some(repo) => {
            c.fetch = Some(CatalogFetch {
                repo: repo.clone(),
                candidates: COPILOT_FILES.iter().map(|f| f.to_string()).collect(),
            });
        }
        None => c.say(
            crate::text!(
                "手元に写しがありません。acm が取りに行くのは GitHub のものだけです",
                "There is no copy on this PC. acm fetches only marketplaces on GitHub"
            ),
            false,
            false,
        ),
    }
}

/// An `extraKnownMarketplaces` entry of Copilot's `settings.json`.
fn copilot_registered(
    r: &Reader<'_>,
    alias: &str,
    src: &Value,
    copy: Option<&MarketCopy>,
    fresh: &Fresh,
) -> CatalogRead {
    use MarketSourceKind as K;
    let kind = str_of(Some(src), "source");
    let url = str_of(Some(src), "url");
    let path = str_of(Some(src), "path");
    let repo = str_of(Some(src), "repo").filter(|v| text::is_owner_repo(v));
    let folder = is_copilot_directory_source(src);
    let (mut source, arg) = match (kind, repo, url) {
        (Some("github"), Some(repo), _) => (
            source_of(K::Github, text::line(repo, MAX_SHOWN)),
            Some(repo),
        ),
        (Some("git"), _, Some(url)) => (source_of(K::Git, url_shown(url)), Some(url)),
        (Some("url"), _, Some(url)) => (source_of(K::Url, url_shown(url)), Some(url)),
        _ if folder => (
            source_of(
                K::Directory,
                path.map(|p| r.shown(Path::new(p))).unwrap_or_default(),
            ),
            path,
        ),
        _ => (
            source_of(K::Unknown, text::line(kind.unwrap_or(""), 80)),
            None,
        ),
    };
    source.git_ref = text::opt_line(str_of(Some(src), "ref"), MAX_NAME);
    let mut c = CatalogRead::new(r.row(HarnessId::Copilot, alias, source, MarketplaceLayer::User));
    c.row.facts.records.push(r.paths.copilot_settings());
    c.row.facts.readd = r.readd(HarnessId::Copilot, arg, str_of(Some(src), "ref"));
    c.repo = match c.row.source.kind {
        K::Github => repo.map(str::to_string),
        K::Git | K::Url => url.and_then(text::github_repo_of),
        _ => None,
    };
    if cli_name_ok(HarnessId::Copilot, alias) {
        c.row.removable = true;
    } else {
        c.refuse(name_reason());
    }

    if c.row.source.kind == K::Unknown {
        copilot_unknown(r, &mut c, kind, copy, fresh);
    } else if folder {
        copilot_folder(r, &mut c, path);
    } else {
        copilot_remote(r, &mut c, copy, fresh);
    }
    c
}

/// An entry acm does not read. Copilot is known to refuse `npm` (and then to
/// read none of the marketplaces of `settings.json`).
fn copilot_unknown(
    r: &Reader<'_>,
    c: &mut CatalogRead,
    kind: Option<&str>,
    copy: Option<&MarketCopy>,
    fresh: &Fresh,
) {
    if let Some(copy) = copy {
        copilot_take_copy(r, c, copy, fresh);
    }
    c.row.state = MarketplaceState::Unsupported;
    let place = format!(
        "~/.copilot/settings.json extraKnownMarketplaces.{}",
        c.row.name
    );
    c.refuse(crate::text!(
        "acm が読めない種類の項目のため、acm では削除しません。手で直す場所: {place}",
        "acm does not remove it because it cannot read this kind of entry. To change it yourself: {place}",
        place = place,
    ));
    if kind == Some("npm") {
        let name = c.row.name.clone();
        c.say(
            crate::text!(
                "Copilot が受け付けない種類の項目(「{name}」)があります。このままだと、Copilot は settings.json で足した marketplace をすべて読みません",
                "There is an entry of a kind Copilot does not accept (“{name}”). As long as it is there, Copilot reads none of the marketplaces added in settings.json",
                name = name,
            ),
            true,
            false,
        );
    } else {
        c.say(
            crate::text!(
                "この種類の marketplace は読めません(Copilot が受け付けるか、acm は確かめていません)",
                "acm cannot read this kind of marketplace (it has not checked whether Copilot accepts it)"
            ),
            false,
            false,
        );
    }
}

/// A folder marketplace of Copilot, read where it is.
fn copilot_folder(r: &Reader<'_>, c: &mut CatalogRead, path: Option<&str>) {
    use MarketplaceState as S;
    if path.is_some_and(on_network) {
        c.fail(S::NetworkPath, network_why());
        return;
    }
    let Some(dir) = absolute(path) else {
        c.row.state = S::Missing;
        c.say(no_source_why(), false, false);
        return;
    };
    c.row.fetched_basis = Some(FetchedBasis::InPlace);
    c.row.facts.root = Some(dir.clone());
    match r.first(None, &dir, &COPILOT_FILES) {
        (Local::Found(v), file) => c.take(v, file, None),
        (Local::Missing, _) => c.fail(S::Missing, missing_why()),
        // The file's own problem, then that no manifest was read.
        (Local::Unreadable(e) | Local::Linked(e), _) => {
            c.say(e, true, false);
            c.fail(S::Invalid, missing_why());
        }
    }
}

// ---- Codex ----------------------------------------------------------------------

/// An environment variable, as [`codex_personal_root`] asks for it.
type Env<'a> = dyn Fn(&str) -> Option<OsString> + 'a;

/// The folder of Codex's personal marketplace
/// (`<root>/.agents/plugins/marketplace.json`): Codex takes `HOME`, then
/// `USERPROFILE` (a non-empty absolute path). `env` is asked only for the
/// real home: a fake one (`ACM_HOME`) is its own.
pub fn codex_personal_root(paths: &Paths, env: &Env<'_>) -> PathBuf {
    if !paths.isolated() {
        for var in ["HOME", "USERPROFILE"] {
            if let Some(p) = env(var)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                return p;
            }
        }
    }
    paths.home().to_path_buf()
}

fn codex(r: &Reader<'_>, env: &Env<'_>) -> HarnessCatalogs {
    let mut out = HarnessCatalogs::default();
    let path = r.paths.codex_config();
    let config = match r.fs.read_all(&path, 16 * 1024 * 1024) {
        Ok(b) => match std::str::from_utf8(&b)
            .ok()
            .and_then(|t| toml::from_str::<toml::Table>(t.trim_start_matches('\u{feff}')).ok())
        {
            Some(t) => Some(t),
            None => {
                out.failures
                    .push(common::invalid_toml(&r.display.path(&path)));
                return out;
            }
        },
        Err(ReadError::NotFound) => {
            out.notes.push(crate::text!(
                "Codex の設定(config.toml)が見つかりません",
                "The Codex settings (config.toml) were not found"
            ));
            None
        }
        Err(_) => {
            out.failures
                .push(common::read_failed(&r.display.path(&path)));
            return out;
        }
    };
    codex_curated(r, &mut out);
    if let Some(config) = &config {
        match config.get("marketplaces").and_then(toml::Value::as_table) {
            Some(markets) => {
                for (alias, m) in markets {
                    out.rows.push(codex_registered(r, alias, m));
                }
            }
            None => out.notes.push(crate::text!(
                "Codex に登録された marketplace はありません",
                "No marketplace is registered in Codex"
            )),
        }
    }
    codex_personal(r, &mut out, env);
    out
}

/// The manifest of a Codex marketplace under `root` (a copy when `copy`).
fn codex_manifest(r: &Reader<'_>, c: &mut CatalogRead, root: &Path, copy: bool) {
    use MarketplaceState as S;
    c.row.facts.root = Some(root.to_path_buf());
    c.copy = copy.then(|| root.to_path_buf());
    match r.first(copy.then_some(root), root, &CODEX_FILES) {
        (Local::Found(v), file) => c.take(v, file, None),
        (Local::Missing, _) => c.fail(S::Missing, missing_why()),
        (Local::Unreadable(e) | Local::Linked(e), _) => c.fail_whole(S::Invalid, e),
    }
}

/// A `[marketplaces.<name>]` of `config.toml`.
fn codex_registered(r: &Reader<'_>, alias: &str, m: &toml::Value) -> CatalogRead {
    use MarketSourceKind as K;
    use MarketplaceState as S;
    let get = |k: &str| m.get(k).and_then(toml::Value::as_str);
    let ty = get("source_type").unwrap_or("");
    let src = get("source");
    let github = src.filter(|_| ty == "git").and_then(text::github_repo_of);
    let source = match ty {
        "local" => source_of(
            K::Directory,
            src.map(|p| r.shown(Path::new(p))).unwrap_or_default(),
        ),
        "git" => match &github {
            Some(repo) => source_of(K::Github, repo.clone()),
            None => source_of(K::Git, url_shown(src.unwrap_or(""))),
        },
        other => source_of(K::Unknown, text::line(other, 80)),
    };
    let mut c = CatalogRead::new(r.row(HarnessId::Codex, alias, source, MarketplaceLayer::User));
    c.row.source.git_ref = text::opt_line(get("ref"), MAX_NAME);
    c.row.source.sub = sub_of(
        m.get("sparse_paths")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(str::to_string),
    );
    c.repo = github;
    c.row.facts.records.push(r.paths.codex_config());
    if matches!(ty, "local" | "git") {
        c.row.facts.readd = r.readd(HarnessId::Codex, src, get("ref"));
    }
    if cli_name_ok(HarnessId::Codex, alias) {
        c.row.removable = true;
    } else {
        c.refuse(name_reason());
    }
    match ty {
        "local" => {
            c.row.fetched_basis = Some(FetchedBasis::InPlace);
            if src.is_some_and(on_network) {
                c.fail(S::NetworkPath, network_why());
            } else if let Some(root) = absolute(src) {
                codex_manifest(r, &mut c, &root, false);
            } else {
                c.fail(S::Missing, no_source_why());
            }
        }
        "git" => {
            // `<name>` is one folder under Codex's own place.
            let root = names::check_relative(alias)
                .ok()
                .filter(|p| p.len() == 1)
                .map(|_| r.paths.codex_installed_marketplaces().join(alias));
            match root.filter(|p| p.is_dir()) {
                Some(root) => {
                    codex_manifest(r, &mut c, &root, true);
                    // Codex records no time; its install record is written
                    // when it fetches or upgrades the copy.
                    let record = root.join(".codex-marketplace-install.json");
                    if record.is_file() {
                        c.copy_time(&record);
                    } else if let Some(f) = c.row.facts.manifest.clone() {
                        c.copy_time(&f);
                    }
                    c.row.facts.gone.push(root);
                }
                None => c.say(
                    crate::text!(
                        "手元に写しがありません(Codex がまだ取得していないか、消されています)",
                        "There is no copy on this PC (Codex has not fetched it yet, or it was removed)"
                    ),
                    false,
                    false,
                ),
            }
        }
        other => {
            c.row.state = S::Unsupported;
            let shown = c.row.name.clone();
            c.say(
                crate::text!(
                    "{shown}: 種類「{ty}」の marketplace は読めません(手元のフォルダーと git のものだけ対応)",
                    "{shown}: acm cannot read a marketplace of type “{ty}” (only folders on this PC and git are supported)",
                    shown = shown,
                    ty = text::line(other, 40),
                ),
                true,
                false,
            );
        }
    }
    c
}

/// The name a manifest gives its marketplace.
fn manifest_name(v: &Value) -> Option<&str> {
    v.get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
}

/// The curated marketplace Codex syncs on its own.
fn codex_curated(r: &Reader<'_>, out: &mut HarnessCatalogs) {
    let root = r.paths.codex_curated();
    if !root.is_dir() {
        return;
    }
    let (v, file) = match r.first(Some(&root), &root, &CODEX_FILES) {
        (Local::Found(v), file) => (v, file),
        (Local::Missing, _) => return,
        (Local::Unreadable(e) | Local::Linked(e), _) => {
            out.failures.push(e);
            return;
        }
    };
    // Installs are recorded under the name in the manifest.
    let Some(name) = manifest_name(&v).map(str::to_string) else {
        out.failures.push(shape_error(&r.display.path(&file)));
        return;
    };
    let source = source_of(MarketSourceKind::Unknown, r.shown(&root));
    let mut c = CatalogRead::new(r.row(HarnessId::Codex, &name, source, MarketplaceLayer::Default));
    c.row.default = true;
    c.row.facts.root = Some(root.clone());
    c.copy = Some(root);
    c.refuse(default_reason(HarnessId::Codex));
    c.copy_time(&file);
    c.take(v, file, None);
    out.rows.push(c);
}

/// The personal marketplace: not registered, read where it is.
fn codex_personal(r: &Reader<'_>, out: &mut HarnessCatalogs, env: &Env<'_>) {
    let root = codex_personal_root(r.paths, env);
    if !names::same(&root, r.paths.home()) && r.paths.codex_dir().is_dir() {
        let shown = r.shown(&root);
        out.notes.push(crate::text!(
            "Codex の個人の marketplace は、環境変数 HOME の下({root})から読まれます(acm の ~ とは別の場所です)",
            "Codex reads its personal marketplace under the environment variable HOME ({root}), which is not the ~ acm uses",
            root = shown,
        ));
    }
    if on_network(&root.to_string_lossy()) {
        return;
    }
    let (found, file) = r.first(None, &root, &CODEX_FILES);
    let (v, problem) = match found {
        Local::Found(v) => (Some(v), None),
        Local::Missing => return,
        Local::Unreadable(e) | Local::Linked(e) => (None, Some(e)),
    };
    let name = v
        .as_ref()
        .and_then(manifest_name)
        .unwrap_or("personal")
        .to_string();
    let source = source_of(MarketSourceKind::Directory, r.shown(&root));
    let mut c =
        CatalogRead::new(r.row(HarnessId::Codex, &name, source, MarketplaceLayer::Personal));
    c.row.fetched_basis = Some(FetchedBasis::InPlace);
    c.row.facts.root = Some(root);
    c.refuse(crate::text!(
        "config.toml に登録されていない個人の marketplace のため、CLI では削除できません",
        "It is your personal marketplace, which config.toml does not register, so the CLI cannot remove it"
    ));
    if let Some(v) = v {
        c.take(v, file, None);
    }
    if let Some(e) = problem {
        c.fail_whole(MarketplaceState::Invalid, e);
    }
    out.rows.push(c);
}

// ---- Copilot's own list --------------------------------------------------------

/// What decides whether a marketplace only Copilot's list has can be
/// removed, read from the files.
#[derive(Debug, Clone, Default)]
pub struct CopilotGuard {
    /// The plugins installed from each marketplace (lower-case name).
    counts: HashMap<String, InstalledCount>,
    /// Marketplaces with a plugin switched on in `settings.json`; `None`
    /// when it cannot be read.
    enabled: Option<HashSet<String>>,
    /// The names Claude Code records or declares; `None` when its files
    /// cannot be read.
    claude: Option<HashSet<String>>,
}

impl CopilotGuard {
    pub fn read(paths: &Paths, fs: &SafeFs) -> Self {
        let r = Reader::new(paths, fs, HashMap::new());
        let counts = installed::counts(paths, fs)
            .into_iter()
            .filter(|((h, _), _)| *h == HarnessId::Copilot)
            .map(|((_, m), n)| (m, n))
            .collect();
        let enabled = r.settings(&paths.copilot_settings()).ok().map(|v| {
            copilot_enabled(v.as_ref())
                .into_iter()
                .map(|(_, market)| market)
                .collect()
        });
        let claude = match (
            r.json(&paths.claude_known_marketplaces()),
            r.settings(&paths.claude_settings()),
        ) {
            (Ok(known), Ok(settings)) => {
                let mut names: HashSet<String> = known
                    .as_ref()
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .map(|(n, _)| n.to_lowercase())
                    .collect();
                names.extend(extra_of(settings).keys().map(|n| n.to_lowercase()));
                Some(names)
            }
            _ => None,
        };
        CopilotGuard {
            counts,
            enabled,
            claude,
        }
    }

    /// Why a marketplace only Copilot's list has is not removed (`None`:
    /// it is).
    fn refusal(&self, name: &str) -> Option<Text> {
        let key = name.to_lowercase();
        if !cli_name_ok(HarnessId::Copilot, name) {
            return Some(name_reason());
        }
        let (Some(enabled), Some(claude)) = (&self.enabled, &self.claude) else {
            return Some(crate::text!(
                "設定のファイルを読めないため、acm では削除しません",
                "acm does not remove it because it cannot read a settings file"
            ));
        };
        if enabled.contains(&key) || self.counts.get(&key).is_some_and(|n| n.plugins > 0) {
            return Some(crate::text!(
                "この marketplace から入れたプラグインがあるため、acm では削除しません",
                "acm does not remove it because plugins are installed from it"
            ));
        }
        claude.contains(&key).then(|| {
            crate::text!(
                "Claude Code に同じ名前の marketplace があるため、acm では削除しません(Copilot の一覧に Claude Code の宣言が出ている可能性があります)",
                "acm does not remove it because Claude Code has a marketplace of the same name (Copilot’s list may be showing what Claude Code declares)"
            )
        })
    }
}

/// A row Copilot's list names that is no registration acm reads.
fn make_cli_only(m: &mut Marketplace, guard: &CopilotGuard) {
    m.layer = MarketplaceLayer::CliOnly;
    m.messages.push(crate::text!(
        "古い登録(config.json)か、組織・Team の marketplace です",
        "It is an older registration (config.json), or a marketplace of your organization or Team"
    ));
    let name = m.facts.key.clone();
    m.reason = guard.refusal(&name);
    m.removable = m.reason.is_none();
    m.manual = (!m.removable && cli_name_ok(HarnessId::Copilot, &name))
        .then(|| format!("copilot plugin marketplace remove {name}"));
}

/// A row Copilot's list calls its default.
fn make_default(m: &mut Marketplace) {
    m.layer = MarketplaceLayer::Default;
    m.default = true;
    m.removable = false;
    m.manual = None;
    m.reason = Some(default_reason(HarnessId::Copilot));
}

/// Lays Copilot's own list over the rows read from its files: the names it
/// lists are marked, a copy it lists becomes a registration
/// ([`MarketplaceLayer::CliOnly`]), a name only it knows gets a row, and a
/// registration of `settings.json` it does not list says so.
pub fn overlay_copilot(
    mut rows: Vec<Marketplace>,
    list: &[CopilotListed],
    guard: &CopilotGuard,
) -> Vec<Marketplace> {
    use MarketplaceLayer as L;
    let mut seen = HashSet::new();
    for l in list {
        let key = l.name.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let mut found = false;
        for m in rows.iter_mut().filter(|m| m.name.to_lowercase() == key) {
            found = true;
            m.cli_listed = Some(true);
            if l.is_default {
                make_default(m);
            } else if m.layer == L::CopyOnly {
                make_cli_only(m, guard);
            }
        }
        if found {
            continue;
        }
        let (kind, shown) = [
            ("GitHub: ", MarketSourceKind::Github),
            ("URL: ", MarketSourceKind::Url),
            ("Local: ", MarketSourceKind::Directory),
        ]
        .into_iter()
        .find_map(|(p, k)| l.source.strip_prefix(p).map(|rest| (k, rest)))
        .unwrap_or((MarketSourceKind::Unknown, l.source.as_str()));
        let mut m = new_row(
            HarnessId::Copilot,
            &l.name,
            source_of(kind, text::line(shown, MAX_SHOWN)),
            L::CliOnly,
            guard.counts.get(&key).copied().unwrap_or_default(),
        );
        m.cli_listed = Some(true);
        if l.is_default {
            make_default(&mut m);
        } else {
            make_cli_only(&mut m, guard);
        }
        rows.push(m);
    }
    for m in rows.iter_mut() {
        if m.layer == L::User && m.cli_listed.is_none() {
            m.cli_listed = Some(false);
            m.messages.push(crate::text!(
                "Copilot の一覧に出ません",
                "It does not appear in Copilot’s list"
            ));
        }
    }
    settle(&mut rows.iter_mut().collect::<Vec<_>>());
    rows
}

// ---- what the CLI allows --------------------------------------------------------

/// Takes the removal away when the harness's CLI cannot be used (`state`:
/// what the scan found).
pub fn apply_cli_state<'a>(
    rows: impl IntoIterator<Item = &'a mut Marketplace>,
    harness: HarnessId,
    state: CliState,
) {
    let Some(program) = manage::program_of(harness) else {
        return;
    };
    for m in rows {
        if !m.removable {
            continue;
        }
        match state {
            CliState::Ready => {}
            CliState::Missing => {
                m.removable = false;
                let name = &m.facts.key;
                if harness == HarnessId::Codex && cli_name_ok(harness, name) {
                    m.manual = Some(format!("codex plugin marketplace remove {name}"));
                    m.reason = Some(crate::text!(
                        "codex の CLI が見つからないため、acm からは追加も削除もできません。codex が PATH にあれば、手で打つコマンドで削除できます",
                        "acm cannot add or remove marketplaces because the codex CLI was not found. With codex on PATH, you can remove it with the command to run yourself"
                    ));
                } else {
                    m.reason = Some(crate::text!(
                        "{cli} の CLI が見つからないため、acm からは追加も削除もできません",
                        "acm cannot add or remove marketplaces because the {cli} CLI was not found",
                        cli = program,
                    ));
                }
            }
            CliState::Moved(var) => {
                m.removable = false;
                m.reason = Some(manage::words::cli_moved(var, program));
            }
        }
    }
}

// ---- the one lookup of a copy ---------------------------------------------------

/// The local copy of the marketplace `mkt` that `harness` keeps (for a
/// marketplace of a folder or a file, the person's own): `None` when there
/// is none, or it cannot be read (logged). Codex's marketplaces are not
/// looked up (acm compares no Codex plugin).
pub fn locate(paths: &Paths, fs: &SafeFs, harness: HarnessId, mkt: &str) -> Option<MarketCopy> {
    let r = Reader::new(paths, fs, HashMap::new());
    match harness {
        HarnessId::Claude => {
            let known = match r.json(&paths.claude_known_marketplaces()) {
                Ok(v) => v,
                Err(e) => {
                    log::info!("marketplace の写しを読めません: {}", e.ja());
                    return None;
                }
            };
            let entry = known.as_ref()?.get(mkt)?;
            let c = claude_known(&r, mkt, entry, None);
            let Some((json, file)) = c.manifest else {
                for s in &c.says {
                    log::info!(
                        "marketplace「{}」の写しを使えません: {}",
                        c.row.name,
                        s.text.ja()
                    );
                }
                return None;
            };
            let at = mtime_secs(&file);
            let date = entry
                .get("lastUpdated")
                .and_then(Value::as_str)
                .filter(|d| looks_iso(d))
                .map(str::to_string)
                .or_else(|| at.and_then(iso));
            Some(MarketCopy {
                name: mkt.to_string(),
                root: c.row.facts.root?,
                file,
                json,
                at,
                date,
            })
        }
        HarnessId::Copilot => {
            let (copies, notes) = copilot_copies(paths, &|p: &Path| r.json(p));
            for n in notes {
                log::info!("Copilot の marketplace の写し: {}", n.ja());
            }
            copies
                .into_iter()
                .find(|c| c.name.to_lowercase() == mkt.to_lowercase())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_passed_to_the_clis() {
        for ok in ["tools", "a.b_c-1", "9x"] {
            assert!(cli_name_ok(HarnessId::Claude, ok), "{ok}");
            assert!(cli_name_ok(HarnessId::Copilot, ok), "{ok}");
        }
        assert!(cli_name_ok(HarnessId::Codex, "a_b-1"));
        assert!(!cli_name_ok(HarnessId::Codex, "a.b"));
        let long = "x".repeat(65);
        for bad in ["", "-x", ".x", "a..b", "a b", "a;b", "a/b", "名前", &long] {
            assert!(!cli_name_ok(HarnessId::Claude, bad), "{bad:?}");
        }
    }

    /// `HOME`, then `USERPROFILE`, for the real home only.
    #[test]
    fn the_personal_root_follows_codex() {
        let os = PathBuf::from(r"C:\data\h");
        let real = Paths::resolve_with(None, || Some(os.clone())).unwrap();
        let env = |home: &'static str| {
            move |var: &str| match var {
                "HOME" => Some(OsString::from(home)),
                "USERPROFILE" => Some(OsString::from(r"C:\data\profile")),
                _ => None,
            }
        };
        assert_eq!(
            codex_personal_root(&real, &env(r"D:\unix-home")),
            PathBuf::from(r"D:\unix-home")
        );
        for unusable in ["", "relative/home"] {
            assert_eq!(
                codex_personal_root(&real, &env(unusable)),
                PathBuf::from(r"C:\data\profile"),
                "{unusable:?}"
            );
        }
        assert_eq!(codex_personal_root(&real, &|_| None), os);
        let fake = Paths::from_home(&os);
        assert_eq!(codex_personal_root(&fake, &env(r"D:\unix-home")), os);
    }
}
