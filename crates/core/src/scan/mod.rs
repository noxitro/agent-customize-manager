//! Read-only scan of the installed assets of every harness.
//!
//! Covers Claude Code, Copilot (CLI / app, plus VS Code's `mcp.json`), OpenCode,
//! Codex, Strata (the app and its DeepSeek Harness agent) and the shared skill
//! folder `~/.agents/skills`. `docs/PLAN.md` records where each location was
//! verified.
//!
//! Skills, agents and commands are collected as *locations* (one per directory
//! entry that a harness reads) and merged by their real path, so one asset lists
//! every harness that reads the same files. MCP servers and plugins are assets of
//! their own configuration entry.
//!
//! Rules: nothing is written; all files are read through [`SafeFs`]; parse
//! failures become `harnesses[].errors` (never "empty"); MCP values are reduced
//! to their shape in [`mcp`].

pub(crate) mod claude;
pub(crate) mod codex;
mod copilot;
pub mod frontmatter;
pub mod gitdir;
pub mod jsonc;
pub mod mcp;
pub(crate) mod opencode;
mod stashed;
mod strata;
pub mod util;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::model::{
    Asset, AssetsResponse, GitFacts, Harness, HarnessId, Kind, LockFacts, McpForm, Origin, Reader,
    Scope, Source, UpdateFacts, Via,
};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize, real_path};
use crate::text;
use crate::text::{Text, common};
use crate::update::names;
use util::Display;

/// `key` of the file `p` is not shaped as expected (an object, a list, ...).
fn unexpected_key(p: &str, key: &str) -> Text {
    text!(
        "{p} の {key} を読めませんでした(形式が想定と違います)",
        "Could not read {key} in {p} (it is not in the expected form)",
        p = p,
        key = key,
    )
}

/// The file `p` parses but is not shaped as expected.
fn unexpected_file(p: &str) -> Text {
    text!(
        "{p} を読めませんでした(形式が想定と違います)",
        "Could not read {p} (it is not in the expected form)",
        p = p,
    )
}

/// Upper bound for configuration files (JSON).
const MAX_CONFIG_BYTES: u64 = 32 * 1024 * 1024;
/// Only the start of a SKILL.md / agent / command file is needed for frontmatter.
const MAX_FRONTMATTER_BYTES: u64 = 64 * 1024;
/// Upper bound for `GET /api/assets/{id}/content`.
pub const MAX_CONTENT_BYTES: u64 = 256 * 1024;
/// Depth limit for `commands/**`.
const MAX_COMMAND_DEPTH: usize = 6;
/// Depth limit for harnesses that look for `**/SKILL.md` (OpenCode, Codex:
/// Codex stops at 6 levels).
const MAX_SKILL_DEPTH: usize = 6;
/// Folders without a `SKILL.md` that one root may descend into before the
/// search is cut short (and reported).
const MAX_NESTED_DIRS: usize = 2_000;

/// How a harness reaches a directory that is being scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// The harness's own folder: `direct`, or `link` when the entry is a link.
    Own,
    /// A folder the harness reads in addition to its own.
    Shared,
    /// Provided by an installed plugin.
    Plugin,
}

/// Which files of a directory are assets.
#[derive(Debug, Clone, Copy)]
enum Layout {
    /// `<dir>/<name>/SKILL.md`; deeper (`<dir>/**/<name>/SKILL.md`) only for
    /// [`Extra::nested`] readers. A folder with a `SKILL.md` is not searched
    /// further.
    Skills,
    /// `<dir>/<name><suffix>` (one level). A `.toml` file is described by its
    /// `name` / `description` keys instead of frontmatter.
    Files(&'static str),
    /// `<dir>/**/<name>.md`
    Commands,
}

/// Extra facts attached to every location of one directory scan.
#[derive(Debug, Clone, Default)]
struct Extra {
    /// Source for every entry (plugin contents).
    source: Option<Source>,
    /// Enabled state of the providing plugin.
    plugin_enabled: Option<bool>,
    /// Look the entry up in `~/.agents/.skill-lock.json`.
    use_lock: bool,
    scope: Option<Scope>,
    /// Readers that also find skills below folders without a `SKILL.md`.
    nested: Vec<(HarnessId, Role)>,
    /// Look `<prefix><folder name>` up in the Strata app's skill switches.
    strata_pref_prefix: Option<&'static str>,
}

/// One directory entry that some harness reads.
#[derive(Debug, Clone)]
struct Location {
    kind: Kind,
    name: String,
    /// The asset path as the harness sees it (before links are resolved).
    seen: PathBuf,
    /// Canonical asset path (skill folder or file).
    real: PathBuf,
    /// Canonical file shown by the content endpoint.
    content: PathBuf,
    readers: Vec<(Reader, Option<bool>)>,
    source: Option<Source>,
    lock_updated_at: Option<String>,
    /// The lock file's entry of a skill right in `~/.agents/skills` (P5).
    lock: Option<LockFacts>,
    /// The harness reaches it through a link (the entry or a folder above
    /// it): its real folder may be in a git working tree (P5).
    linked: bool,
    /// Notes found while collecting (e.g. SKILL.md links out of its folder).
    notes: Vec<Text>,
    scope: Scope,
}

/// Source info from the skills tool's lock file ([`Paths::skill_lock`]).
#[derive(Debug, Clone)]
struct LockEntry {
    source: Source,
    updated_at: Option<String>,
    /// The entry as written (`folder` is filled in where it is found).
    facts: LockFacts,
}

/// Scan state.
struct Ctx<'a> {
    paths: &'a Paths,
    fs: SafeFs,
    display: Display,
    detected: [bool; 5],
    errors: [Vec<Text>; 5],
    locations: Vec<Location>,
    assets: Vec<Asset>,
    /// `~/.claude/settings.json#skillOverrides`
    claude_skill_overrides: HashMap<String, String>,
    /// `~/.claude/settings.json#enabledPlugins`
    claude_enabled_plugins: HashMap<String, bool>,
    /// `.mcp.json` approvals in `~/.claude/settings.json`
    claude_mcpjson: claude::McpjsonApprovals,
    /// `~/.copilot/settings.json#disabledSkills`
    copilot_disabled_skills: HashSet<String>,
    /// `~/.copilot/settings.json#enabledPlugins`
    copilot_enabled_plugins: HashMap<String, bool>,
    /// The folder marketplaces of `~/.copilot/settings.json#extraKnownMarketplaces`.
    copilot_directory_markets: HashSet<String>,
    /// The lock file's entries by their key in lower case.
    lock: HashMap<String, LockEntry>,
    /// Keys (lower case) that more than one entry has once lower-cased:
    /// acm cannot tell which one a folder is.
    lock_clash: HashSet<String>,
    /// The upward search for `.git` of linked skills (P5).
    git: gitdir::Search,
    /// Skill permissions and agent switches of the OpenCode config.
    opencode: opencode::State,
    /// `[[skills.config]]` of `config.toml`.
    codex: codex::State,
    /// `skillPreferences.<id>.enabled` of the Strata app.
    strata_skill_prefs: HashMap<String, bool>,
    /// `agentTools.custom` of the Strata app (scanned after the skills).
    strata_tools: Option<Value>,
    /// Existence checks of MCP commands (local fixed drives only, cached).
    probe: mcp::FileProbe,
    /// `permissions.deny` names of `Agent(<name>)` / `Task(<name>)` rules.
    claude_denied_agents: HashSet<String>,
    /// Errors that belong to no harness (acm's ledger).
    global_errors: Vec<Text>,
    /// Settings files read from memory instead of the disk ([`scan_overlaid`]).
    overlay: Overlay,
    /// Budget of folders for the nested skill search of one root.
    nested_limit: usize,
    nested_left: usize,
    /// The current root ran out of budget.
    nested_cut: bool,
}

/// Facts of a merged asset that decide a reader's enabled state.
struct MergeInfo {
    /// Normalised `SKILL.md` paths, as seen and resolved.
    skill_files: Vec<String>,
    /// `disable: true` / `disabled: true` in the frontmatter.
    fm_disabled: bool,
}

/// Scans everything. Never fails: problems are reported per harness.
pub fn scan(paths: &Paths) -> AssetsResponse {
    let mut ctx = Ctx::new(paths);
    ctx.run();
    ctx.finish()
}

/// Settings files as they would be: normalised path → new bytes (`None`:
/// the file would be gone). Used to tell what a plan would switch.
pub type Overlay = HashMap<String, Option<Vec<u8>>>;

/// [`scan`], reading the settings files (and acm's ledger) of `overlay`
/// from it instead of the disk. Folders are still listed from the disk.
pub fn scan_overlaid(paths: &Paths, overlay: &Overlay) -> AssetsResponse {
    let mut ctx = Ctx::new(paths);
    ctx.overlay = overlay.clone();
    ctx.run();
    ctx.finish()
}

/// [`scan`], with every `<folder>/.git` that the search for git working
/// trees looked at (tests: the search never reaches the real profile).
#[doc(hidden)]
pub fn scan_recording_git_probes(paths: &Paths) -> (AssetsResponse, Vec<PathBuf>) {
    let mut ctx = Ctx::new(paths);
    ctx.git.probes = Some(Vec::new());
    ctx.run();
    ctx.finish_recorded()
}

impl<'a> Ctx<'a> {
    fn new(paths: &'a Paths) -> Self {
        let detected = HarnessId::ALL.map(|h| {
            let dir = match h {
                HarnessId::Claude => paths.claude_dir(),
                HarnessId::Copilot => paths.copilot_dir(),
                HarnessId::Opencode => paths.opencode_dir(),
                HarnessId::Codex => paths.codex_dir(),
                // The DeepSeek Harness CLI, or the Strata app's data.
                HarnessId::Strata => {
                    if paths.strata_home().is_dir() {
                        return true;
                    }
                    paths.dsh_home().to_path_buf()
                }
            };
            dir.is_dir()
        });
        Self {
            paths,
            fs: SafeFs::new(paths),
            display: Display::new(paths.home()),
            detected,
            errors: Default::default(),
            locations: Vec::new(),
            assets: Vec::new(),
            claude_skill_overrides: HashMap::new(),
            claude_enabled_plugins: HashMap::new(),
            claude_mcpjson: Default::default(),
            copilot_disabled_skills: HashSet::new(),
            copilot_enabled_plugins: HashMap::new(),
            copilot_directory_markets: HashSet::new(),
            lock: HashMap::new(),
            lock_clash: HashSet::new(),
            git: gitdir::Search::new(paths),
            opencode: Default::default(),
            codex: Default::default(),
            strata_skill_prefs: HashMap::new(),
            strata_tools: None,
            probe: mcp::FileProbe::new(),
            claude_denied_agents: HashSet::new(),
            global_errors: Vec::new(),
            overlay: Overlay::new(),
            nested_limit: MAX_NESTED_DIRS,
            nested_left: MAX_NESTED_DIRS,
            nested_cut: false,
        }
    }

    fn detected(&self, h: HarnessId) -> bool {
        self.detected[h.index()]
    }

    fn error(&mut self, h: HarnessId, msg: Text) {
        let list = &mut self.errors[h.index()];
        if !list.contains(&msg) {
            list.push(msg);
        }
    }

    /// Harnesses that read `~/.agents/skills`, among the detected ones
    /// (Copilot, OpenCode, Codex and DeepSeek Harness all document it).
    fn shared_readers(&self) -> Vec<HarnessId> {
        [
            HarnessId::Copilot,
            HarnessId::Opencode,
            HarnessId::Codex,
            HarnessId::Strata,
        ]
        .into_iter()
        .filter(|h| self.detected(*h))
        .collect()
    }

    fn run(&mut self) {
        self.load_claude_settings();
        self.load_copilot_settings();
        self.load_lock();
        let opencode_configs = self.load_opencode_configs();
        let codex_config = self.load_codex_config();
        self.load_strata_state();

        // Skills.
        let p = self.paths;
        let mut claude_dir_readers = vec![(HarnessId::Claude, Role::Own)];
        if self.detected(HarnessId::Copilot) {
            claude_dir_readers.push((HarnessId::Copilot, Role::Shared));
        }
        // OpenCode reads `~/.claude/skills/**/SKILL.md` (also the folders that
        // Claude Code itself skips, such as `synced/<id>/<skill>`).
        let mut claude_nested = Vec::new();
        if self.detected(HarnessId::Opencode) {
            claude_dir_readers.push((HarnessId::Opencode, Role::Shared));
            claude_nested.push((HarnessId::Opencode, Role::Shared));
        }
        self.scan_dir(
            Kind::Skill,
            &p.claude_skills(),
            Layout::Skills,
            &claude_dir_readers,
            HarnessId::Claude,
            &Extra {
                nested: claude_nested,
                ..Extra::default()
            },
        );
        self.scan_dir(
            Kind::Skill,
            &p.copilot_skills(),
            Layout::Skills,
            &[(HarnessId::Copilot, Role::Own)],
            HarnessId::Copilot,
            &Extra::default(),
        );
        let shared: Vec<(HarnessId, Role)> = self
            .shared_readers()
            .into_iter()
            .map(|h| (h, Role::Shared))
            .collect();
        let err_owner = shared.first().map(|s| s.0).unwrap_or(HarnessId::Copilot);
        let shared_nested: Vec<(HarnessId, Role)> = shared
            .iter()
            .copied()
            .filter(|(h, _)| matches!(h, HarnessId::Opencode | HarnessId::Codex))
            .collect();
        self.scan_dir(
            Kind::Skill,
            &p.shared_skills(),
            Layout::Skills,
            &shared,
            err_owner,
            &Extra {
                use_lock: true,
                nested: shared_nested,
                ..Extra::default()
            },
        );
        self.scan_opencode_files();
        self.scan_codex_files();
        self.scan_strata_skills();

        // Agents and commands.
        self.scan_dir(
            Kind::Agent,
            &p.claude_agents(),
            Layout::Files(".md"),
            &[(HarnessId::Claude, Role::Own)],
            HarnessId::Claude,
            &Extra::default(),
        );
        self.scan_dir(
            Kind::Command,
            &p.claude_commands(),
            Layout::Commands,
            &[(HarnessId::Claude, Role::Own)],
            HarnessId::Claude,
            &Extra::default(),
        );
        self.scan_dir(
            Kind::Agent,
            &p.copilot_agents(),
            Layout::Files(".agent.md"),
            &[(HarnessId::Copilot, Role::Own)],
            HarnessId::Copilot,
            &Extra::default(),
        );

        // MCP servers and plugins (plugins also add skills/agents/commands).
        self.scan_claude_mcp();
        self.scan_claude_plugins();
        self.scan_copilot_mcp();
        self.scan_vscode_mcp();
        self.scan_copilot_plugins();
        self.scan_opencode_config(&opencode_configs);
        if let Some(cfg) = &codex_config {
            self.scan_codex_mcp(cfg);
            self.scan_codex_plugins(cfg);
        }
        self.scan_strata_mcp();
    }

    // ---- reading -------------------------------------------------------------

    fn read_failure(&self, path: &Path, e: &ReadError) -> Text {
        let shown = self.display.path(path);
        match e {
            ReadError::Denied => common::read_denied(&shown),
            ReadError::TooLarge => common::read_too_large(&shown),
            _ => common::read_failed(&shown),
        }
    }

    /// A settings file: from the overlay when it holds that path, otherwise
    /// through [`SafeFs`].
    fn read_config(&self, path: &Path) -> Result<Vec<u8>, ReadError> {
        if let Some(v) = self.overlay.get(&normalize(path)) {
            return v.clone().ok_or(ReadError::NotFound);
        }
        self.fs.read_all(path, MAX_CONFIG_BYTES)
    }

    /// Reads and parses a JSON (or JSONC) file. `None` when the file is missing
    /// (normal) or broken (an error is recorded for `h`).
    fn read_json<T: DeserializeOwned>(
        &mut self,
        h: HarnessId,
        path: &Path,
        jsonc: bool,
    ) -> Option<T> {
        let bytes = match self.read_config(path) {
            Ok(b) => b,
            Err(ReadError::NotFound) => return None,
            Err(e) => {
                let msg = self.read_failure(path, &e);
                self.error(h, msg);
                return None;
            }
        };
        let parsed = if jsonc {
            std::str::from_utf8(&bytes)
                .ok()
                .and_then(|t| jsonc::parse(t).ok())
                .and_then(|v| serde_json::from_value(v).ok())
        } else {
            // The serde error text is dropped on purpose: it can quote values.
            serde_json::from_slice::<T>(&bytes).ok()
        };
        if parsed.is_none() {
            let kind = if jsonc { "JSONC" } else { "JSON" };
            let msg = common::invalid_json(&self.display.path(path), kind);
            self.error(h, msg);
        }
        parsed
    }

    /// Reads and parses a TOML file into a JSON value. `None` when the file is
    /// missing (normal) or broken (an error is recorded for `h`). The parser's
    /// message is dropped: it quotes the offending line.
    fn read_toml(&mut self, h: HarnessId, path: &Path) -> Option<Value> {
        let bytes = match self.read_config(path) {
            Ok(b) => b,
            Err(ReadError::NotFound) => return None,
            Err(e) => {
                let msg = self.read_failure(path, &e);
                self.error(h, msg);
                return None;
            }
        };
        let parsed = parse_toml(&bytes);
        if parsed.is_none() {
            let msg = common::invalid_toml(&self.display.path(path));
            self.error(h, msg);
        }
        parsed
    }

    /// The skills tool's lock file: the source of each shared skill it
    /// installed, and the entry as written (P5). The source column says
    /// `owner/repo` only for an entry whose `sourceType` is `github`.
    fn load_lock(&mut self) {
        #[derive(serde::Deserialize)]
        struct Lock {
            version: Option<Value>,
            skills: Option<BTreeMap<String, Value>>,
        }
        let path = self.paths.skill_lock();
        let owners = self.shared_readers();
        let owner = owners.first().copied().unwrap_or(HarnessId::Copilot);
        let before = self.errors[owner.index()].len();
        let Some(lock) = self.read_json::<Lock>(owner, &path, false) else {
            // Copy the error about this file (if any) to every harness that
            // reads the shared folder.
            let added = self.errors[owner.index()][before..].to_vec();
            for h in owners.iter().skip(1) {
                for msg in &added {
                    self.error(*h, msg.clone());
                }
            }
            return;
        };
        let version = lock.version.as_ref().and_then(Value::as_u64);
        for (key, entry) in lock.skills.unwrap_or_default() {
            let s = |k: &str| entry.get(k).and_then(Value::as_str).map(str::to_string);
            let label = s("source")
                .filter(|v| is_owner_repo(v))
                .or_else(|| s("sourceUrl").and_then(|u| github_owner_repo(&u)));
            let is_github = s("sourceType").is_some_and(|t| t.eq_ignore_ascii_case("github"));
            let source = match label {
                Some(l) if is_github => Source::github(l),
                _ => Source::manual(),
            };
            let facts = LockFacts {
                file: path.clone(),
                key: key.clone(),
                version,
                source: s("source"),
                source_type: s("sourceType"),
                source_url: s("sourceUrl"),
                git_ref: s("ref"),
                commit: s("commit"),
                skill_path: s("skillPath"),
                skill_name: s("skillName"),
                skill_folder_hash: s("skillFolderHash"),
                install_mode: s("installMode"),
                plugin_name: s("pluginName"),
                updated_at: s("updatedAt"),
                folder: PathBuf::new(),
            };
            let low = key.to_lowercase();
            if self.lock.contains_key(&low) {
                self.lock_clash.insert(low.clone());
            }
            self.lock.insert(
                low,
                LockEntry {
                    source,
                    updated_at: s("updatedAt"),
                    facts,
                },
            );
        }
    }

    /// The lock file's entry of the folder `file_name` right in
    /// `~/.agents/skills` (`path`), unless two keys name it once
    /// lower-cased (a note says so then).
    fn lock_entry(&self, file_name: &str, path: &Path, notes: &mut Vec<Text>) -> Option<LockEntry> {
        let low = file_name.to_lowercase();
        if self.lock_clash.contains(&low) {
            let p = self.display.path(&self.paths.skill_lock());
            notes.push(text!(
                "ロックファイル({p})に、大文字と小文字だけが違う名前の記録が複数あるため、どの記録の skill か分かりません",
                "The lock file ({p}) has several entries whose names differ only in case, so acm cannot tell which one is this skill",
                p = p,
            ));
            return None;
        }
        let mut entry = self.lock.get(&low).cloned()?;
        entry.facts.folder = path.to_path_buf();
        Some(entry)
    }

    // ---- directories -----------------------------------------------------------

    /// Collects the locations of one directory. A missing directory is normal.
    fn scan_dir(
        &mut self,
        kind: Kind,
        dir: &Path,
        layout: Layout,
        readers: &[(HarnessId, Role)],
        err_owner: HarnessId,
        extra: &Extra,
    ) {
        let depth = match layout {
            Layout::Commands => MAX_COMMAND_DEPTH,
            Layout::Skills if !extra.nested.is_empty() => MAX_SKILL_DEPTH,
            _ => 1,
        };
        // Each root gets its own budget of folders to descend into.
        self.nested_left = self.nested_limit;
        self.nested_cut = false;
        self.walk(kind, dir, layout, readers, err_owner, extra, false, depth);
        if self.nested_cut {
            let p = self.display.path(dir);
            let msg = text!(
                "{p} の下が大きすぎるため、途中までしか読んでいません",
                "{p} holds too many folders, so acm read only part of it",
                p = p,
            );
            let mut owners: Vec<HarnessId> = extra.nested.iter().map(|(h, _)| *h).collect();
            owners.dedup();
            for h in owners {
                self.error(h, msg.clone());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        kind: Kind,
        dir: &Path,
        layout: Layout,
        readers: &[(HarnessId, Role)],
        err_owner: HarnessId,
        extra: &Extra,
        parent_is_link: bool,
        depth: usize,
    ) {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {
                if dir.exists() {
                    let msg = common::dir_unreadable(&self.display.path(dir));
                    self.error(err_owner, msg);
                }
                return;
            }
        };
        let mut entries: Vec<(String, PathBuf)> = rd
            .filter_map(Result::ok)
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| !n.starts_with('.'))
            .collect();
        entries.sort();
        // The lock file names the skills right in `~/.agents/skills` only:
        // `~/.agents/skills/x/y` is not the entry `y` (P1-8).
        let lock_here = extra.use_lock && names::same(dir, &self.paths.shared_skills());
        for (file_name, path) in entries {
            let is_link = std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);
            let Some(real) = real_path(&path) else {
                if is_link {
                    let msg = common::link_broken(&self.display.path(&path));
                    self.error(err_owner, msg);
                }
                continue;
            };
            let linked = parent_is_link || is_link;
            let mut notes: Vec<Text> = Vec::new();
            let (name, content) = match layout {
                Layout::Skills => {
                    if !real.is_dir() {
                        continue;
                    }
                    let skill_md = real.join("SKILL.md");
                    if !skill_md.is_file() {
                        // `**/SKILL.md` readers look further down, but not into
                        // installed packages, and only within the budget.
                        let package = file_name.eq_ignore_ascii_case("node_modules");
                        if depth > 1 && !extra.nested.is_empty() && !package {
                            if self.nested_left == 0 {
                                self.nested_cut = true;
                                continue;
                            }
                            self.nested_left -= 1;
                            let nested = extra.nested.clone();
                            self.walk(
                                kind,
                                &path,
                                layout,
                                &nested,
                                err_owner,
                                extra,
                                linked,
                                depth - 1,
                            );
                        }
                        continue;
                    }
                    // A SKILL.md that is itself a link may point anywhere. It is
                    // still read only through SafeFs (deny-list checked on the
                    // open handle); the asset says where it really comes from.
                    let md_is_link = std::fs::symlink_metadata(&skill_md)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false);
                    if md_is_link {
                        let outside = real_path(&skill_md)
                            .and_then(|t| t.parent().map(|d| normalize(d) != normalize(&real)))
                            .unwrap_or(true);
                        if outside {
                            let target = real_path(&skill_md).map(|t| self.display.path(&t));
                            notes.push(match target {
                                Some(t) => text!(
                                    "SKILL.md はフォルダーの外のファイル({t})へのリンクです",
                                    "SKILL.md is a link to a file outside its folder ({t})",
                                    t = t,
                                ),
                                None => text!(
                                    "SKILL.md はフォルダーの外のファイル(不明)へのリンクです",
                                    "SKILL.md is a link to a file outside its folder (acm cannot tell which)"
                                ),
                            });
                        }
                    }
                    (file_name.clone(), skill_md)
                }
                Layout::Files(suffix) => {
                    let Some(stem) = strip_suffix_ci(&file_name, suffix) else {
                        continue;
                    };
                    if !real.is_file() {
                        continue;
                    }
                    (stem.to_string(), real.clone())
                }
                Layout::Commands => {
                    if real.is_dir() {
                        if depth > 1 {
                            self.walk(
                                kind,
                                &path,
                                layout,
                                readers,
                                err_owner,
                                extra,
                                linked,
                                depth - 1,
                            );
                        }
                        continue;
                    }
                    let Some(stem) = strip_suffix_ci(&file_name, ".md") else {
                        continue;
                    };
                    (stem.to_string(), real.clone())
                }
            };
            let lock = if lock_here {
                self.lock_entry(&file_name, &path, &mut notes)
            } else {
                None
            };
            // The Strata app's own switch for skills written in its Skills page.
            let pref = extra.strata_pref_prefix.and_then(|prefix| {
                self.strata_skill_prefs
                    .get(&format!("{prefix}{file_name}"))
                    .copied()
            });
            let readers = readers
                .iter()
                .map(|(h, role)| {
                    let via = match role {
                        Role::Own if linked => Via::Link,
                        Role::Own => Via::Direct,
                        Role::Shared => Via::Shared,
                        Role::Plugin => Via::Plugin,
                    };
                    let enabled = if *role == Role::Plugin {
                        extra.plugin_enabled
                    } else {
                        Some(pref.unwrap_or(true))
                    };
                    (Reader::new(*h, via, None), enabled)
                })
                .collect();
            self.locations.push(Location {
                kind,
                name,
                seen: path.clone(),
                real,
                content,
                readers,
                source: extra
                    .source
                    .clone()
                    .or_else(|| lock.as_ref().map(|l| l.source.clone())),
                lock_updated_at: lock.as_ref().and_then(|l| l.updated_at.clone()),
                lock: lock.map(|l| l.facts),
                linked,
                notes: std::mem::take(&mut notes),
                scope: extra.scope.unwrap_or(Scope::User),
            });
        }
    }

    // ---- merge -------------------------------------------------------------------

    /// Enabled state of `kind` named any of `names` for harness `h`
    /// (plugin-provided readers carry their plugin's state already).
    fn reader_enabled(
        &self,
        kind: Kind,
        h: HarnessId,
        names: &[String],
        info: &MergeInfo,
    ) -> Option<bool> {
        match (h, kind) {
            // `skillOverrides: {"name": "off"}` hides a skill (commands are skills).
            (HarnessId::Claude, Kind::Skill | Kind::Command) => Some(!names.iter().any(|n| {
                self.claude_skill_overrides
                    .get(n)
                    .is_some_and(|v| v.eq_ignore_ascii_case("off"))
            })),
            // `permissions.deny: ["Agent(name)"]` keeps Claude from using it.
            (HarnessId::Claude, Kind::Agent) => {
                Some(!names.iter().any(|n| self.claude_denied_agents.contains(n)))
            }
            (HarnessId::Copilot, Kind::Skill) => Some(
                !names
                    .iter()
                    .any(|n| self.copilot_disabled_skills.contains(n)),
            ),
            (HarnessId::Opencode, Kind::Skill) => Some(!self.opencode.skill_denied(names)),
            (HarnessId::Opencode, Kind::Agent) => {
                Some(!info.fm_disabled && !self.opencode.agent_disabled(names))
            }
            (HarnessId::Codex, Kind::Skill) => self.codex.skill_enabled(names, &info.skill_files),
            _ => Some(true),
        }
    }

    fn merge_locations(&mut self) {
        let mut groups: BTreeMap<(Kind, String), Vec<Location>> = BTreeMap::new();
        for loc in std::mem::take(&mut self.locations) {
            groups
                .entry((loc.kind, normalize(&loc.real)))
                .or_default()
                .push(loc);
        }
        for ((kind, _), mut locs) in groups {
            // Best location first: the one with the most direct reader.
            locs.sort_by_key(|l| l.readers.iter().map(|(r, _)| r.via).min());
            let first = &locs[0];
            let mut warnings: Vec<Text> = Vec::new();
            for loc in &locs {
                for n in &loc.notes {
                    if !warnings.contains(n) {
                        warnings.push(n.clone());
                    }
                }
            }
            let file_label = first
                .content
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let is_toml = file_label.to_ascii_lowercase().ends_with(".toml");
            let mut fm_disabled = false;
            let (fm_name, description) = if is_toml {
                // A TOML agent can also carry config overrides (MCP servers
                // with their env); only `name` and `description` are taken.
                match self.fs.read_all(&first.content, MAX_CONFIG_BYTES) {
                    Ok(b) => match parse_toml(&b) {
                        Some(v) => {
                            let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim);
                            (
                                s("name").filter(|n| !n.is_empty()).map(str::to_string),
                                s("description").unwrap_or_default().to_string(),
                            )
                        }
                        None => {
                            warnings.push(common::invalid_toml(&file_label));
                            (None, String::new())
                        }
                    },
                    Err(e) => {
                        warnings.push(self.read_failure(&first.content, &e));
                        (None, String::new())
                    }
                }
            } else {
                match self.fs.read(&first.content, MAX_FRONTMATTER_BYTES) {
                    Ok(b) => {
                        let text = String::from_utf8_lossy(&b.data);
                        match frontmatter::parse(&text) {
                            frontmatter::Parsed::Ok(f) => {
                                fm_disabled = f.disabled == Some(true);
                                (f.name, f.description.unwrap_or_default())
                            }
                            frontmatter::Parsed::Missing => {
                                warnings.push(text!(
                                    "{file} に frontmatter がありません",
                                    "{file} has no frontmatter",
                                    file = file_label,
                                ));
                                (None, String::new())
                            }
                            frontmatter::Parsed::Invalid(f) => {
                                warnings.push(text!(
                                    "{file} の frontmatter を解釈できませんでした(YAML の形式が正しくありません)",
                                    "Could not read the frontmatter of {file} (it is not valid YAML)",
                                    file = file_label,
                                ));
                                fm_disabled = f.disabled == Some(true);
                                (f.name, f.description.unwrap_or_default())
                            }
                        }
                    }
                    Err(e) => {
                        warnings.push(self.read_failure(&first.content, &e));
                        (None, String::new())
                    }
                }
            };
            let mut names: Vec<String> = locs.iter().map(|l| l.name.clone()).collect();
            if let Some(n) = &fm_name {
                names.push(n.clone());
            }
            names.sort();
            names.dedup();
            let mut skill_files: Vec<String> = Vec::new();
            if kind == Kind::Skill {
                for loc in &locs {
                    skill_files.push(normalize(&loc.seen.join("SKILL.md")));
                    skill_files.push(normalize(&loc.content));
                }
            }
            let info = MergeInfo {
                skill_files,
                fm_disabled,
            };

            // One reader per harness, with its best `via` and its own state.
            let mut per_harness: BTreeMap<HarnessId, (Via, Option<bool>, PathBuf)> =
                BTreeMap::new();
            for loc in &locs {
                for (r, loc_enabled) in &loc.readers {
                    let enabled = if r.via == Via::Plugin {
                        *loc_enabled
                    } else if *loc_enabled == Some(false) {
                        Some(false)
                    } else {
                        self.reader_enabled(kind, r.harness, &names, &info)
                    };
                    let slot =
                        per_harness
                            .entry(r.harness)
                            .or_insert((r.via, enabled, loc.seen.clone()));
                    if r.via < slot.0 {
                        *slot = (r.via, enabled, loc.seen.clone());
                    }
                }
            }
            let readers: Vec<Reader> = per_harness
                .iter()
                .map(|(h, (via, e, _))| Reader::new(*h, *via, *e))
                .collect();
            let seen: Vec<(HarnessId, PathBuf)> = per_harness
                .iter()
                .map(|(h, (_, _, p))| (*h, p.clone()))
                .collect();
            let states: Vec<(HarnessId, Option<bool>)> =
                per_harness.iter().map(|(h, (_, e, _))| (*h, *e)).collect();
            // Any harness on: on (each harness's own state is in `readers`).
            let enabled = if states.iter().any(|(_, e)| *e == Some(true)) {
                Some(true)
            } else if !states.is_empty() && states.iter().all(|(_, e)| *e == Some(false)) {
                Some(false)
            } else if states.is_empty() {
                Some(true)
            } else {
                None
            };

            let upd = self.update_facts(kind, &locs);
            let source_loc = locs.iter().find(|l| l.source.is_some());
            let source = source_loc
                .and_then(|l| l.source.clone())
                .or_else(|| upd.git.as_ref().map(|g| self.git_source(g)))
                .unwrap_or_else(Source::manual);
            let updated_at = locs
                .iter()
                .find_map(|l| l.lock_updated_at.clone())
                .or_else(|| util::mtime(&first.content));
            let name = fm_name.unwrap_or_else(|| first.name.clone());
            let shared = readers.len() > 1;
            // Keyed by the display path (home-relative), so ids survive a moved
            // home and do not depend on the machine's user name.
            let shown = self.display.path(&first.real);
            self.assets.push(Asset {
                id: util::asset_id(kind.as_str(), &format!("fs:{}", shown.to_lowercase())),
                kind,
                name,
                description,
                scope: first.scope,
                update: source.update_state(),
                source,
                enabled,
                updated_at,
                checked_at: None,
                update_info: None,
                path: Some(shown),
                shared_real_path: shared,
                project: None,
                content_file: (!is_toml).then_some(file_label),
                mcp: None,
                warnings,
                stashed: false,
                content_path: (!is_toml).then(|| first.content.clone()),
                origin: Origin::Files {
                    names: names.clone(),
                    seen,
                    fm_disabled,
                },
                upd,
                readers,
            });
        }
    }

    /// What the update checks need about a merged skill, agent or command
    /// (P5): the lock file's entry, the git working tree of a linked
    /// skill's real folder, the plugin that ships it.
    fn update_facts(&mut self, kind: Kind, locs: &[Location]) -> UpdateFacts {
        let plugin_loc = locs
            .iter()
            .find(|l| l.readers.iter().any(|(r, _)| r.via == Via::Plugin));
        if let Some(loc) = plugin_loc {
            return UpdateFacts {
                parent_plugin: self.plugin_of(loc),
                ..UpdateFacts::default()
            };
        }
        let lock = locs.iter().find_map(|l| l.lock.clone());
        let git = if kind == Kind::Skill && locs.iter().any(|l| l.linked) {
            self.git
                .find(&locs[0].real)
                .map(|found| gitdir::facts(&self.fs, &found))
        } else {
            None
        };
        UpdateFacts {
            lock,
            git,
            plugin: None,
            parent_plugin: None,
        }
    }

    /// The asset id of the plugin whose folder holds `loc` (the deepest one
    /// of the same harness).
    fn plugin_of(&self, loc: &Location) -> Option<String> {
        let harness = loc
            .readers
            .iter()
            .find(|(r, _)| r.via == Via::Plugin)?
            .0
            .harness;
        self.assets
            .iter()
            .filter(|a| a.kind == Kind::Plugin && a.readers.iter().any(|r| r.harness == harness))
            .filter_map(|a| match &a.origin {
                Origin::Plugin { config, .. } if names::contains(config, &loc.seen) => {
                    Some((names::parts(config).len(), a.id.clone()))
                }
                _ => None,
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, id)| id)
    }

    /// The source column of a skill in a git working tree:
    /// `git: <host>/<path>` (P5).
    fn git_source(&self, g: &GitFacts) -> Source {
        let place = if g.git_dir.is_dir() {
            gitdir::remote_place(&self.fs, &g.git_dir, g.branch.as_deref())
        } else {
            None
        };
        Source::github(gitdir::label(place.as_ref(), &g.toplevel, &self.display))
    }

    fn finish(self) -> AssetsResponse {
        self.finish_recorded().0
    }

    /// The response, and the `.git` probes when they were recorded.
    fn finish_recorded(mut self) -> (AssetsResponse, Vec<PathBuf>) {
        self.merge_locations();
        let probes = self.git.probes.take().unwrap_or_default();
        // After every other asset, to notice one that is back in its place.
        self.scan_ledger();
        let mut assets = std::mem::take(&mut self.assets);
        assets.sort_by(|a, b| {
            (a.kind, a.name.to_lowercase(), &a.path, &a.id).cmp(&(
                b.kind,
                b.name.to_lowercase(),
                &b.path,
                &b.id,
            ))
        });
        let harnesses = HarnessId::ALL
            .iter()
            .map(|h| Harness {
                id: *h,
                name: h.name().to_string(),
                detected: self.detected(*h),
                errors: std::mem::take(&mut self.errors[h.index()]),
            })
            .collect();
        // The plugin switches go through the official CLIs (P4b).
        let search = self.paths.cli_search();
        let state = |name: &str| {
            use crate::model::CliState;
            if crate::cli::resolve_in(name, &search).is_err() {
                CliState::Missing
            } else if let Some(var) = self.paths.cli_moved(name) {
                CliState::Moved(var)
            } else {
                CliState::Ready
            }
        };
        let mut resp = AssetsResponse {
            assets,
            harnesses,
            errors: std::mem::take(&mut self.global_errors),
            updates: None,
            cli: crate::model::CliFound {
                claude: state("claude"),
                copilot: state("copilot"),
                git: state("git"),
                // `cli_moved` has no variable for codex (acm follows
                // `CODEX_HOME` itself), so it is found or missing.
                codex: state("codex"),
            },
        };
        crate::write::toggle::annotate(&mut resp);
        // P5: how each asset is updated, and the stored checks (no network).
        let store = crate::update::state::Store::load(self.paths);
        crate::update::annotate(&mut resp, self.paths, &store);
        (resp, probes)
    }

    // ---- shared helpers for MCP / plugins ------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn push_mcp(
        &mut self,
        harness: HarnessId,
        form: McpForm,
        name: &str,
        entry: &Value,
        scope: Scope,
        project: Option<&Path>,
        config_file: &Path,
        enabled: Option<bool>,
    ) {
        let shape = mcp::json_shape(entry);
        self.push_mcp_shape(
            harness,
            form,
            name,
            shape,
            String::new(),
            scope,
            project,
            config_file,
            enabled,
        );
    }

    /// Adds one MCP server from its [`mcp::Shape`]; `None` is reported as a
    /// server entry of an unexpected form.
    #[allow(clippy::too_many_arguments)]
    fn push_mcp_shape(
        &mut self,
        harness: HarnessId,
        form: McpForm,
        name: &str,
        shape: Option<mcp::Shape<'_>>,
        description: String,
        scope: Scope,
        project: Option<&Path>,
        config_file: &Path,
        enabled: Option<bool>,
    ) {
        let config = self.display.path(config_file);
        let probe = &self.probe;
        let Some(summary) = shape.map(|s| s.summary(&config, &|p| probe.is_file(p))) else {
            self.error(harness, common::mcp_shape(&config, name));
            return;
        };
        let project_key = project.and_then(|p| p.to_str()).map(str::to_string);
        let project = project.map(|p| self.display.path(p));
        let key = format!(
            "{}|{}|{}|{}|{}",
            harness.as_str(),
            scope.as_str(),
            config.to_lowercase(),
            project.as_deref().unwrap_or("").to_lowercase(),
            name
        );
        let source = Source::manual();
        self.assets.push(Asset {
            id: util::asset_id(Kind::Mcp.as_str(), &key),
            kind: Kind::Mcp,
            name: name.to_string(),
            description,
            readers: vec![Reader::new(harness, Via::Direct, enabled)],
            scope,
            update: source.update_state(),
            source,
            enabled,
            updated_at: None,
            checked_at: None,
            update_info: None,
            path: Some(config),
            shared_real_path: false,
            project,
            content_file: None,
            mcp: Some(summary),
            warnings: Vec::new(),
            stashed: false,
            content_path: None,
            origin: Origin::Mcp {
                form,
                config: config_file.to_path_buf(),
                name: name.to_string(),
                project_key,
                approved: enabled == Some(true),
                blocked: None,
            },
            upd: Default::default(),
        });
    }

    /// Adds every server of an `{name: entry}` object.
    #[allow(clippy::too_many_arguments)]
    fn push_mcp_map(
        &mut self,
        harness: HarnessId,
        form: McpForm,
        servers: Option<&Value>,
        key_name: &str,
        scope: Scope,
        project: Option<&Path>,
        config_file: &Path,
        enabled_of: &dyn Fn(&str) -> Option<bool>,
    ) {
        let Some(servers) = servers else { return };
        let Some(map) = servers.as_object() else {
            let msg = unexpected_key(&self.display.path(config_file), key_name);
            self.error(harness, msg);
            return;
        };
        for (name, entry) in map {
            let enabled = enabled_of(name);
            self.push_mcp(
                harness,
                form,
                name,
                entry,
                scope,
                project,
                config_file,
                enabled,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_plugin(
        &mut self,
        harness: HarnessId,
        name: &str,
        key: &str,
        marketplace: Option<&str>,
        description: String,
        scope: Scope,
        project: Option<&Path>,
        dir: &Path,
        enabled: Option<bool>,
        updated_at: Option<String>,
    ) -> usize {
        let source = match marketplace {
            Some(m) => Source::plugin(m),
            None => Source::manual(),
        };
        let project = project.map(|p| self.display.path(p));
        let id_key = format!(
            "{}|{}|{}|{key}",
            harness.as_str(),
            scope.as_str(),
            project.as_deref().unwrap_or("").to_lowercase()
        );
        self.assets.push(Asset {
            id: util::asset_id(Kind::Plugin.as_str(), &id_key),
            kind: Kind::Plugin,
            name: name.to_string(),
            description,
            readers: vec![Reader::new(harness, Via::Direct, enabled)],
            scope,
            update: source.update_state(),
            source,
            enabled,
            updated_at,
            checked_at: None,
            update_info: None,
            path: Some(self.display.path(dir)),
            shared_real_path: false,
            project,
            content_file: None,
            mcp: None,
            warnings: Vec::new(),
            stashed: false,
            content_path: None,
            origin: Origin::Plugin {
                key: key.to_string(),
                config: dir.to_path_buf(),
            },
            upd: Default::default(),
        });
        self.assets.len() - 1
    }

    /// Skills / agents / commands shipped inside a plugin folder.
    #[allow(clippy::too_many_arguments)]
    fn scan_plugin_contents(
        &mut self,
        harness: HarnessId,
        dir: &Path,
        plugin_name: &str,
        enabled: Option<bool>,
        scope: Scope,
        agent_suffix: &'static str,
        with_commands: bool,
    ) {
        let extra = Extra {
            source: Some(Source::plugin(plugin_name)),
            plugin_enabled: enabled,
            scope: Some(scope),
            ..Extra::default()
        };
        let readers = [(harness, Role::Plugin)];
        self.scan_dir(
            Kind::Skill,
            &dir.join("skills"),
            Layout::Skills,
            &readers,
            harness,
            &extra,
        );
        self.scan_dir(
            Kind::Agent,
            &dir.join("agents"),
            Layout::Files(agent_suffix),
            &readers,
            harness,
            &extra,
        );
        if with_commands {
            self.scan_dir(
                Kind::Command,
                &dir.join("commands"),
                Layout::Commands,
                &readers,
                harness,
                &extra,
            );
        }
    }

    /// `(description, name, file)` of the first readable plugin manifest among
    /// `candidates`, plus warnings for manifests that exist but cannot be read.
    fn manifest_description(&mut self, candidates: &[PathBuf]) -> (Option<Manifest>, Vec<Text>) {
        let mut warnings = Vec::new();
        for c in candidates {
            if !c.is_file() {
                continue;
            }
            let bytes = match self.fs.read_all(c, MAX_CONFIG_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    warnings.push(self.read_failure(c, &e));
                    continue;
                }
            };
            let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
                warnings.push(common::invalid_json(&self.display.path(c), "JSON"));
                continue;
            };
            let desc = v
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let name = v.get("name").and_then(Value::as_str).map(str::to_string);
            return (Some((desc, name, c.clone())), warnings);
        }
        (None, warnings)
    }

    /// `version` of a plugin manifest that [`Ctx::manifest_description`]
    /// read (P5: the installed version). `None` when it has none.
    fn manifest_version(&self, file: &Path) -> Option<String> {
        let bytes = self.fs.read_all(file, MAX_CONFIG_BYTES).ok()?;
        let v = serde_json::from_slice::<Value>(&bytes).ok()?;
        v.get("version")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
}

/// `(description, name, manifest file)` of a plugin manifest.
type Manifest = (String, Option<String>, PathBuf);

/// TOML text → JSON value (read-only use). `None` for invalid UTF-8 or TOML.
pub(crate) fn parse_toml(bytes: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    toml::from_str::<Value>(text).ok()
}

/// `*` / `?` wildcard match (OpenCode permission patterns).
pub(crate) fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn strip_suffix_ci<'s>(s: &'s str, suffix: &str) -> Option<&'s str> {
    let cut = s.len().checked_sub(suffix.len())?;
    let (head, tail) = (s.get(..cut)?, s.get(cut..)?);
    (tail.eq_ignore_ascii_case(suffix) && !head.is_empty()).then_some(head)
}

fn is_owner_repo(s: &str) -> bool {
    let mut parts = s.split('/');
    let ok = |p: Option<&str>| {
        p.is_some_and(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// `owner/repo` of a github.com URL.
fn github_owner_repo(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let rest = rest.split(['?', '#']).next()?;
    let mut it = rest.trim_end_matches('/').split('/');
    let owner = it.next()?;
    let repo = it.next()?.trim_end_matches(".git");
    let label = format!("{owner}/{repo}");
    is_owner_repo(&label).then_some(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_repo_parsing() {
        assert!(is_owner_repo("vercel-labs/agent-skills"));
        assert!(!is_owner_repo("https://x/y"));
        assert!(!is_owner_repo("a/b/c"));
        assert_eq!(
            github_owner_repo("https://github.com/vercel-labs/skills.git").as_deref(),
            Some("vercel-labs/skills")
        );
        assert_eq!(github_owner_repo("https://gitlab.com/a/b"), None);
    }

    /// A root with more folders than the budget is cut short and reported
    /// for the harnesses that search it; `node_modules` is never entered.
    #[test]
    fn nested_search_has_a_budget() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        std::fs::create_dir_all(home.join(".config").join("opencode")).unwrap();
        let skills = home.join(".agents").join("skills");
        for i in 0..10 {
            std::fs::create_dir_all(skills.join("big").join(format!("d{i}"))).unwrap();
        }
        let write = |rel: &str| {
            let f = skills.join(rel).join("SKILL.md");
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(
                &f,
                format!(
                    "---
name: {rel}
---
"
                ),
            )
            .unwrap();
        };
        write("zz/deep");
        write("node_modules/pkg");
        let paths = Paths::from_home(home);
        let run = |limit: usize| {
            let mut ctx = Ctx::new(&paths);
            ctx.nested_limit = limit;
            ctx.run();
            ctx.finish()
        };
        let cut = "~/.agents/skills の下が大きすぎるため、途中までしか読んでいません";
        let r = run(3);
        let oc: Vec<&str> = r.harnesses[HarnessId::Opencode.index()]
            .errors
            .iter()
            .map(Text::ja)
            .collect();
        assert_eq!(oc, [cut], "{oc:?}");
        assert_eq!(
            r.harnesses[HarnessId::Opencode.index()].errors[0].en(),
            "~/.agents/skills holds too many folders, so acm read only part of it"
        );
        assert!(
            !r.assets.iter().any(|a| a.name == "zz/deep"),
            "cut before zz"
        );
        let r = run(MAX_NESTED_DIRS);
        assert!(r.harnesses.iter().all(|h| h.errors.is_empty()));
        assert!(r.assets.iter().any(|a| a.name == "zz/deep"));
        assert!(!r.assets.iter().any(|a| a.name == "node_modules/pkg"));
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*", "anything"));
        assert!(wildcard("internal-*", "internal-x"));
        assert!(!wildcard("internal-*", "x-internal"));
        assert!(wildcard("a?c", "abc"));
        assert!(wildcard("pdf", "pdf"));
        assert!(!wildcard("pdf", "pdfx"));
        assert!(wildcard("*-*", "a-b"));
        assert!(!wildcard("", "a"));
    }

    #[test]
    fn toml_values() {
        let v = parse_toml(b"a = 1\n[t]\nb = \"x\"\n").unwrap();
        assert_eq!(v["t"]["b"], "x");
        assert!(parse_toml(b"[broken").is_none());
        assert!(parse_toml(&[0xff, 0xfe]).is_none());
    }

    #[test]
    fn suffix() {
        assert_eq!(strip_suffix_ci("x.agent.md", ".agent.md"), Some("x"));
        assert_eq!(strip_suffix_ci("X.MD", ".md"), Some("X"));
        assert_eq!(strip_suffix_ci(".md", ".md"), None);
        assert_eq!(strip_suffix_ci("x.txt", ".md"), None);
    }
}
