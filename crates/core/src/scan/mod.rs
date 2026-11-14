//! Read-only scan of the installed assets of every harness.
//!
//! P2a covers Claude Code, Copilot (CLI / app, plus VS Code's `mcp.json`) and the
//! shared skill folder `~/.agents/skills`. OpenCode, Codex and Strata are only
//! detected here; they appear as readers of the shared folder.
//!
//! Skills, agents and commands are collected as *locations* (one per directory
//! entry that a harness reads) and merged by their real path, so one asset lists
//! every harness that reads the same files. MCP servers and plugins are assets of
//! their own configuration entry.
//!
//! Rules: nothing is written; all files are read through [`SafeFs`]; parse
//! failures become `harnesses[].errors` (never "empty"); MCP values are reduced
//! to their shape in [`mcp`].

mod claude;
mod copilot;
pub mod frontmatter;
pub mod jsonc;
pub mod mcp;
pub mod util;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::model::{Asset, AssetsResponse, Harness, HarnessId, Kind, Reader, Scope, Source, Via};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize, real_path};
use util::Display;

/// Upper bound for configuration files (JSON).
const MAX_CONFIG_BYTES: u64 = 32 * 1024 * 1024;
/// Only the start of a SKILL.md / agent / command file is needed for frontmatter.
const MAX_FRONTMATTER_BYTES: u64 = 64 * 1024;
/// Upper bound for `GET /api/assets/{id}/content`.
pub const MAX_CONTENT_BYTES: u64 = 256 * 1024;
/// Depth limit for `commands/**`.
const MAX_COMMAND_DEPTH: usize = 6;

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
    /// `<dir>/<name>/SKILL.md`
    Skills,
    /// `<dir>/<name><suffix>` (one level)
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
}

/// One directory entry that some harness reads.
#[derive(Debug, Clone)]
struct Location {
    kind: Kind,
    name: String,
    /// Canonical asset path (skill folder or file).
    real: PathBuf,
    /// Canonical file shown by the content endpoint.
    content: PathBuf,
    readers: Vec<(Reader, Option<bool>)>,
    source: Option<Source>,
    lock_updated_at: Option<String>,
    /// Notes found while collecting (e.g. SKILL.md links out of its folder).
    notes: Vec<String>,
    scope: Scope,
}

/// Source info from `~/.agents/.skill-lock.json`.
#[derive(Debug, Clone)]
struct LockEntry {
    source: Source,
    updated_at: Option<String>,
}

/// Scan state.
struct Ctx<'a> {
    paths: &'a Paths,
    fs: SafeFs,
    display: Display,
    detected: [bool; 5],
    errors: [Vec<String>; 5],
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
    lock: HashMap<String, LockEntry>,
}

/// Scans everything. Never fails: problems are reported per harness.
pub fn scan(paths: &Paths) -> AssetsResponse {
    let mut ctx = Ctx::new(paths);
    ctx.run();
    ctx.finish()
}

impl<'a> Ctx<'a> {
    fn new(paths: &'a Paths) -> Self {
        let detected = HarnessId::ALL.map(|h| {
            let dir = match h {
                HarnessId::Claude => paths.claude_dir(),
                HarnessId::Copilot => paths.copilot_dir(),
                HarnessId::Opencode => paths.opencode_dir(),
                HarnessId::Codex => paths.codex_dir(),
                HarnessId::Strata => paths.dsh_home().to_path_buf(),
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
            lock: HashMap::new(),
        }
    }

    fn detected(&self, h: HarnessId) -> bool {
        self.detected[h.index()]
    }

    fn error(&mut self, h: HarnessId, msg: String) {
        let list = &mut self.errors[h.index()];
        if !list.contains(&msg) {
            list.push(msg);
        }
    }

    /// Harnesses that read `~/.agents/skills`, among the detected ones.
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

        // Skills.
        let p = self.paths;
        let mut claude_dir_readers = vec![(HarnessId::Claude, Role::Own)];
        if self.detected(HarnessId::Copilot) {
            claude_dir_readers.push((HarnessId::Copilot, Role::Shared));
        }
        self.scan_dir(
            Kind::Skill,
            &p.claude_skills(),
            Layout::Skills,
            &claude_dir_readers,
            HarnessId::Claude,
            &Extra::default(),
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
        self.scan_dir(
            Kind::Skill,
            &p.shared_skills(),
            Layout::Skills,
            &shared,
            err_owner,
            &Extra {
                use_lock: true,
                ..Extra::default()
            },
        );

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
    }

    // ---- reading -------------------------------------------------------------

    fn read_failure(&self, path: &Path, e: &ReadError) -> String {
        let shown = self.display.path(path);
        match e {
            ReadError::Denied => format!("{shown} は読みません(認証情報の可能性があるため)"),
            ReadError::TooLarge => format!("{shown} を読めませんでした(ファイルが大きすぎます)"),
            _ => format!("{shown} を読めませんでした"),
        }
    }

    /// Reads and parses a JSON (or JSONC) file. `None` when the file is missing
    /// (normal) or broken (an error is recorded for `h`).
    fn read_json<T: DeserializeOwned>(
        &mut self,
        h: HarnessId,
        path: &Path,
        jsonc: bool,
    ) -> Option<T> {
        let bytes = match self.fs.read_all(path, MAX_CONFIG_BYTES) {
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
            let msg = format!(
                "{} を読めませんでした({kind} の形式が正しくありません)",
                self.display.path(path)
            );
            self.error(h, msg);
        }
        parsed
    }

    fn load_lock(&mut self) {
        #[derive(serde::Deserialize)]
        struct Lock {
            skills: Option<BTreeMap<String, Value>>,
        }
        let path = self.paths.skill_lock();
        let owners = self.shared_readers();
        let owner = owners.first().copied().unwrap_or(HarnessId::Copilot);
        let Some(lock) = self.read_json::<Lock>(owner, &path, false) else {
            // Copy a parse error to every harness that reads the shared folder.
            if let Some(msg) = self.errors[owner.index()].last().cloned()
                && msg.contains(".skill-lock.json")
            {
                for h in owners.iter().skip(1) {
                    self.error(*h, msg.clone());
                }
            }
            return;
        };
        for (name, entry) in lock.skills.unwrap_or_default() {
            let s = |k: &str| entry.get(k).and_then(Value::as_str).map(str::to_string);
            let label = s("source")
                .filter(|v| is_owner_repo(v))
                .or_else(|| s("sourceUrl").and_then(|u| github_owner_repo(&u)));
            let is_github = s("sourceType").is_none_or(|t| t.eq_ignore_ascii_case("github"))
                || s("sourceUrl").is_some_and(|u| github_owner_repo(&u).is_some());
            let source = match label {
                Some(l) if is_github => Source::github(l),
                _ => Source::manual(),
            };
            self.lock.insert(
                name.to_lowercase(),
                LockEntry {
                    source,
                    updated_at: s("updatedAt"),
                },
            );
        }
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
            _ => 1,
        };
        self.walk(kind, dir, layout, readers, err_owner, extra, false, depth);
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
                    let msg = format!("{} を読めませんでした", self.display.path(dir));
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
        for (file_name, path) in entries {
            let is_link = std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);
            let Some(real) = real_path(&path) else {
                if is_link {
                    let msg = format!("{} のリンク先が見つかりません", self.display.path(&path));
                    self.error(err_owner, msg);
                }
                continue;
            };
            let linked = parent_is_link || is_link;
            let mut notes: Vec<String> = Vec::new();
            let (name, content) = match layout {
                Layout::Skills => {
                    if !real.is_dir() {
                        continue;
                    }
                    let skill_md = real.join("SKILL.md");
                    if !skill_md.is_file() {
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
                            notes.push(format!(
                                "SKILL.md はフォルダーの外のファイル({})へのリンクです",
                                real_path(&skill_md)
                                    .map(|t| self.display.path(&t))
                                    .unwrap_or_else(|| "不明".into())
                            ));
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
            let lock = if extra.use_lock {
                self.lock.get(&file_name.to_lowercase()).cloned()
            } else {
                None
            };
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
                        Some(true)
                    };
                    (Reader { harness: *h, via }, enabled)
                })
                .collect();
            self.locations.push(Location {
                kind,
                name,
                real,
                content,
                readers,
                source: extra
                    .source
                    .clone()
                    .or_else(|| lock.as_ref().map(|l| l.source.clone())),
                lock_updated_at: lock.and_then(|l| l.updated_at),
                notes: std::mem::take(&mut notes),
                scope: extra.scope.unwrap_or(Scope::User),
            });
        }
    }

    // ---- merge -------------------------------------------------------------------

    /// Enabled state of `kind` named any of `names` for harness `h`
    /// (plugin-provided readers carry their plugin's state already).
    fn reader_enabled(&self, kind: Kind, h: HarnessId, names: &[String]) -> Option<bool> {
        match (h, kind) {
            // `skillOverrides: {"name": "off"}` hides a skill (commands are skills).
            (HarnessId::Claude, Kind::Skill | Kind::Command) => Some(!names.iter().any(|n| {
                self.claude_skill_overrides
                    .get(n)
                    .is_some_and(|v| v.eq_ignore_ascii_case("off"))
            })),
            (HarnessId::Copilot, Kind::Skill) => Some(
                !names
                    .iter()
                    .any(|n| self.copilot_disabled_skills.contains(n)),
            ),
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
            let mut warnings: Vec<String> = Vec::new();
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
            let (fm_name, description) = match self.fs.read(&first.content, MAX_FRONTMATTER_BYTES) {
                Ok(b) => {
                    let text = String::from_utf8_lossy(&b.data);
                    match frontmatter::parse(&text) {
                        frontmatter::Parsed::Ok(f) => (f.name, f.description.unwrap_or_default()),
                        frontmatter::Parsed::Missing => {
                            warnings.push(format!("{file_label} に frontmatter がありません"));
                            (None, String::new())
                        }
                        frontmatter::Parsed::Invalid(f) => {
                            warnings.push(format!(
                                "{file_label} の frontmatter を解釈できませんでした(YAML の形式が正しくありません)"
                            ));
                            (f.name, f.description.unwrap_or_default())
                        }
                    }
                }
                Err(e) => {
                    warnings.push(self.read_failure(&first.content, &e));
                    (None, String::new())
                }
            };
            let mut names: Vec<String> = locs.iter().map(|l| l.name.clone()).collect();
            if let Some(n) = &fm_name {
                names.push(n.clone());
            }
            names.sort();
            names.dedup();

            // One reader per harness, with its best `via`.
            let mut per_harness: BTreeMap<HarnessId, (Via, Option<bool>)> = BTreeMap::new();
            for loc in &locs {
                for (r, plugin_enabled) in &loc.readers {
                    let enabled = if r.via == Via::Plugin {
                        *plugin_enabled
                    } else {
                        self.reader_enabled(kind, r.harness, &names)
                    };
                    let slot = per_harness.entry(r.harness).or_insert((r.via, enabled));
                    if r.via < slot.0 {
                        *slot = (r.via, enabled);
                    }
                }
            }
            let readers: Vec<Reader> = per_harness
                .iter()
                .map(|(h, (via, _))| Reader {
                    harness: *h,
                    via: *via,
                })
                .collect();
            let states: Vec<(HarnessId, Option<bool>)> =
                per_harness.iter().map(|(h, (_, e))| (*h, *e)).collect();
            let enabled = if states.iter().any(|(_, e)| *e == Some(true)) {
                for (h, e) in &states {
                    if *e == Some(false) {
                        warnings.push(format!("{} では無効になっています", h.name()));
                    }
                }
                Some(true)
            } else if !states.is_empty() && states.iter().all(|(_, e)| *e == Some(false)) {
                Some(false)
            } else if states.is_empty() {
                Some(true)
            } else {
                None
            };

            let source_loc = locs.iter().find(|l| l.source.is_some());
            let source = source_loc
                .and_then(|l| l.source.clone())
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
                path: Some(shown),
                shared_real_path: shared,
                project: None,
                content_file: Some(file_label),
                mcp: None,
                warnings,
                content_path: Some(first.content.clone()),
                readers,
            });
        }
    }

    fn finish(mut self) -> AssetsResponse {
        self.merge_locations();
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
        AssetsResponse { assets, harnesses }
    }

    // ---- shared helpers for MCP / plugins ------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn push_mcp(
        &mut self,
        harness: HarnessId,
        name: &str,
        entry: &Value,
        scope: Scope,
        project: Option<&Path>,
        config_file: &Path,
        enabled: Option<bool>,
    ) {
        let config = self.display.path(config_file);
        let Some(summary) = mcp::summarize(entry, &config) else {
            self.error(
                harness,
                format!("{config} の MCP サーバー「{name}」の設定が想定と違う形式です"),
            );
            return;
        };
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
            description: String::new(),
            readers: vec![Reader {
                harness,
                via: Via::Direct,
            }],
            scope,
            update: source.update_state(),
            source,
            enabled,
            updated_at: None,
            path: Some(config),
            shared_real_path: false,
            project,
            content_file: None,
            mcp: Some(summary),
            warnings: Vec::new(),
            content_path: None,
        });
    }

    /// Adds every server of an `{name: entry}` object.
    #[allow(clippy::too_many_arguments)]
    fn push_mcp_map(
        &mut self,
        harness: HarnessId,
        servers: Option<&Value>,
        key_name: &str,
        scope: Scope,
        project: Option<&Path>,
        config_file: &Path,
        enabled_of: &dyn Fn(&str) -> Option<bool>,
    ) {
        let Some(servers) = servers else { return };
        let Some(map) = servers.as_object() else {
            let msg = format!(
                "{} の {key_name} を読めませんでした(形式が想定と違います)",
                self.display.path(config_file)
            );
            self.error(harness, msg);
            return;
        };
        for (name, entry) in map {
            let enabled = enabled_of(name);
            self.push_mcp(harness, name, entry, scope, project, config_file, enabled);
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
            readers: vec![Reader {
                harness,
                via: Via::Direct,
            }],
            scope,
            update: source.update_state(),
            source,
            enabled,
            updated_at,
            path: Some(self.display.path(dir)),
            shared_real_path: false,
            project,
            content_file: None,
            mcp: None,
            warnings: Vec::new(),
            content_path: None,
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
            use_lock: false,
            scope: Some(scope),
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
    fn manifest_description(&mut self, candidates: &[PathBuf]) -> (Option<Manifest>, Vec<String>) {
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
                warnings.push(format!(
                    "{} を読めませんでした(JSON の形式が正しくありません)",
                    self.display.path(c)
                ));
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
}

/// `(description, name, manifest file)` of a plugin manifest.
type Manifest = (String, Option<String>, PathBuf);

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

    #[test]
    fn suffix() {
        assert_eq!(strip_suffix_ci("x.agent.md", ".agent.md"), Some("x"));
        assert_eq!(strip_suffix_ci("X.MD", ".md"), Some("X"));
        assert_eq!(strip_suffix_ci(".md", ".md"), None);
        assert_eq!(strip_suffix_ci("x.txt", ".md"), None);
    }
}
