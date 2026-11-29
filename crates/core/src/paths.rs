//! Path table for acm.
//!
//! Every path acm touches is derived from a single "home" root. The root is the
//! user's home directory, or the value of the `ACM_HOME` environment variable when
//! it is set and non-empty. Tests point `ACM_HOME` (or [`Paths::from_home`]) at a
//! temporary fake home so that nothing in the real profile is read or written.
//!
//! The harness path table (Claude Code, Copilot, OpenCode, Codex, Strata and the
//! shared skill folder) lives here too. Besides home, five roots can be moved by
//! the environment. With `ACM_HOME` set, every one of them is derived from the
//! fake home and the environment is ignored, so a test never reaches the real
//! profile:
//!
//! | root | from the environment | default and under `ACM_HOME` |
//! |---|---|---|
//! | `%APPDATA%` (VS Code) | `APPDATA` | `~/AppData/Roaming` |
//! | `$XDG_CONFIG_HOME` (OpenCode) | `XDG_CONFIG_HOME` | `~/.config` |
//! | `$XDG_DATA_HOME` (OpenCode's keys) | `XDG_DATA_HOME` | `~/.local/share` |
//! | `$CODEX_HOME` (Codex) | `CODEX_HOME` | `~/.codex` |
//! | `$DSH_HOME` (DeepSeek Harness, Strata's agent) | `DSH_HOME` | `~/.dsh` |
//! | `$STRATA_HOME` (the Strata app's data) | `STRATA_HOME` | `~/.strata` |
//! | `%LOCALAPPDATA%` (Copilot's marketplace cache) | `LOCALAPPDATA` | `~/AppData/Local` |
//! | `$COPILOT_CACHE_HOME` (Copilot's cache) | `COPILOT_CACHE_HOME` | `%LOCALAPPDATA%/copilot` |
//! | `$XDG_STATE_HOME` (the skills tool's lock file) | `XDG_STATE_HOME` | none: `~/.agents/.skill-lock.json` |
//!
//! git (P5) gets its own environment ([`Paths::git_env`]): acm's, less the
//! variables that would point it at another repository or settings, or
//! loosen its checks, for the real home; an emptied one with the fake home
//! as `HOME` and no system settings for a fake home. The official CLIs'
//! marketplace commands (stage M), which clone with git, get the CLIs'
//! environment less the same variables ([`Paths::market_cli_env`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Environment variable that replaces the home root for all paths.
pub const ACM_HOME_ENV: &str = "ACM_HOME";

/// Environment variable of Strata's (DeepSeek Harness) home.
pub const DSH_HOME_ENV: &str = "DSH_HOME";

/// Environment variable of the Strata app's data folder.
pub const STRATA_HOME_ENV: &str = "STRATA_HOME";

/// Environment variable of Codex's home.
pub const CODEX_HOME_ENV: &str = "CODEX_HOME";

/// Environment variable of the XDG config root (OpenCode reads it on Windows too).
pub const XDG_CONFIG_HOME_ENV: &str = "XDG_CONFIG_HOME";

/// Environment variable of the XDG data root (OpenCode keeps `auth.json` there).
pub const XDG_DATA_HOME_ENV: &str = "XDG_DATA_HOME";

/// Environment variable of Copilot's platform cache folder.
pub const COPILOT_CACHE_HOME_ENV: &str = "COPILOT_CACHE_HOME";

/// Environment variable of the XDG state root (the skills tool keeps its
/// lock file there when it is set).
pub const XDG_STATE_HOME_ENV: &str = "XDG_STATE_HOME";

/// Variables of acm's environment that a git command never gets (P5): the
/// ones that point git at another repository, index or settings, that a
/// calling session may have added (`GIT_CONFIG_PARAMETERS`,
/// `GIT_CONFIG_COUNT`), that start programs or prompts, that loosen TLS or
/// the allowed protocols, that print credentials (`GIT_CURL_VERBOSE`), and
/// the Git Bash path conversion switches (which break `file://`). The
/// person's own `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
/// `GIT_CONFIG_NOSYSTEM`, `GIT_SSH` and `GIT_SSH_COMMAND` are kept.
pub const GIT_ENV_REMOVED: &[&str] = &[
    // `git rev-parse --local-env-vars`
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    // The search, the programs and the prompts.
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_EXEC_PATH",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_ASK_YESNO",
    // Protocols, TLS and what is printed.
    "GIT_ALLOW_PROTOCOL",
    "GIT_SSL_NO_VERIFY",
    "GIT_CURL_VERBOSE",
    // Git Bash's path conversion.
    "MSYS_NO_PATHCONV",
    "MSYS2_ARG_CONV_EXCL",
];

/// Prefixes of the variables in [`GIT_ENV_REMOVED`]'s sense: the numbered
/// settings a session adds, and every trace switch.
pub const GIT_ENV_REMOVED_PREFIXES: &[&str] =
    &["GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_", "GIT_TRACE"];

/// What a git command does (P5), for [`Paths::git_env`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitPhase {
    /// Reads only (checks and plans): no optional locks either.
    Read,
    /// Writes the working tree (the merge of an update, its undo).
    Write,
}

/// Environment variable that moves Claude Code's `~/.claude` (acm does not
/// follow it: plugin switches are refused while it is set).
pub const CLAUDE_CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// Environment variable that moves Copilot's `~/.copilot` (as above).
pub const COPILOT_HOME_ENV: &str = "COPILOT_HOME";

/// Name of the state directory under the home root.
pub const STATE_DIR_NAME: &str = ".acm";

/// The path table could not be made. `Display` is the Japanese of
/// [`PathsError::text`].
#[derive(Debug)]
pub enum PathsError {
    NoHome,
}

impl PathsError {
    /// The sentence for a message box (no end).
    pub fn text(&self) -> crate::text::Text {
        match self {
            PathsError::NoHome => crate::text!(
                "ホームディレクトリが見つかりません(ACM_HOME も未設定です)",
                "The home folder was not found (ACM_HOME is not set either)"
            ),
        }
    }
}

impl std::fmt::Display for PathsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text().ja())
    }
}

impl std::error::Error for PathsError {}

/// Resolved path table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
    appdata: PathBuf,
    dsh_home: PathBuf,
    config_home: PathBuf,
    data_home: PathBuf,
    codex_home: PathBuf,
    strata_home: PathBuf,
    local_appdata: PathBuf,
    copilot_cache: Option<PathBuf>,
    /// `$XDG_STATE_HOME`, when set for the real home ([`Paths::skill_lock`]).
    state_home: Option<PathBuf>,
    /// The home is a fake one (`ACM_HOME`, tests): external CLIs are pointed
    /// at it too ([`Paths::cli_env`]).
    isolated: bool,
    /// `PATH` used to find external CLIs instead of the process's (tests
    /// put stub commands there).
    cli_path: Option<OsString>,
    /// [`CLAUDE_CONFIG_DIR_ENV`] / [`COPILOT_HOME_ENV`], when set in the
    /// environment of a real home ([`Paths::cli_moved`]).
    cli_moved: Vec<&'static str>,
}

/// An absolute path from a non-empty environment value.
fn env_dir(value: Option<OsString>) -> Option<PathBuf> {
    value
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Each of `paths` as written, then each resolved form that differs
/// (`std::fs::canonicalize`, without the `\\?\` prefix; none when it
/// cannot be resolved), once each.
fn written_and_resolved(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let resolved: Vec<PathBuf> = paths
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .map(|c| PathBuf::from(crate::scan::util::strip_verbatim(&c.to_string_lossy())))
        .collect();
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths.into_iter().chain(resolved) {
        let key = crate::safefs::normalize(&p);
        if !out.iter().any(|q| crate::safefs::normalize(q) == key) {
            out.push(p);
        }
    }
    out
}

impl Paths {
    /// Resolves the home root from `ACM_HOME`, falling back to the OS home dir.
    /// Without `ACM_HOME`, the other roots come from the environment (see the
    /// module docs); relative or empty values are ignored.
    pub fn resolve() -> Result<Self, PathsError> {
        let fake_home = std::env::var_os(ACM_HOME_ENV).filter(|v| !v.is_empty());
        let faked = fake_home.is_some();
        let mut paths = Self::resolve_with(fake_home, std::env::home_dir)?;
        if faked {
            // Everything stays under the fake home.
            return Ok(paths);
        }
        if let Some(a) = env_dir(std::env::var_os("APPDATA")) {
            paths.appdata = a;
        }
        if let Some(d) = env_dir(std::env::var_os(DSH_HOME_ENV)) {
            paths.dsh_home = d;
        }
        if let Some(d) = env_dir(std::env::var_os(XDG_CONFIG_HOME_ENV)) {
            paths.config_home = d;
        }
        if let Some(d) = env_dir(std::env::var_os(XDG_DATA_HOME_ENV)) {
            paths.data_home = d;
        }
        if let Some(d) = env_dir(std::env::var_os(CODEX_HOME_ENV)) {
            paths.codex_home = d;
        }
        if let Some(d) = env_dir(std::env::var_os(STRATA_HOME_ENV)) {
            paths.strata_home = d;
        }
        if let Some(d) = env_dir(std::env::var_os("LOCALAPPDATA")) {
            paths.local_appdata = d;
        }
        paths.copilot_cache = env_dir(std::env::var_os(COPILOT_CACHE_HOME_ENV));
        paths.state_home = env_dir(std::env::var_os(XDG_STATE_HOME_ENV));
        for var in [CLAUDE_CONFIG_DIR_ENV, COPILOT_HOME_ENV] {
            if std::env::var_os(var).is_some_and(|v| !v.is_empty()) {
                paths.cli_moved.push(var);
            }
        }
        Ok(paths)
    }

    /// Testable core of [`Paths::resolve`]: `acm_home` is the raw value of
    /// `ACM_HOME`, `os_home` supplies the OS home directory.
    pub fn resolve_with(
        acm_home: Option<OsString>,
        os_home: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Self, PathsError> {
        if let Some(value) = acm_home.filter(|v| !v.is_empty()) {
            return Ok(Self::from_home(PathBuf::from(value)));
        }
        os_home()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Self::from_home)
            .map(|mut p| {
                p.isolated = false;
                p
            })
            .ok_or(PathsError::NoHome)
    }

    /// Builds the table from an explicit home root. The other roots are derived
    /// from it (see the module docs).
    pub fn from_home(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self {
            appdata: home.join("AppData").join("Roaming"),
            dsh_home: home.join(".dsh"),
            config_home: home.join(".config"),
            data_home: home.join(".local").join("share"),
            codex_home: home.join(".codex"),
            strata_home: home.join(".strata"),
            local_appdata: home.join("AppData").join("Local"),
            copilot_cache: None,
            state_home: None,
            isolated: true,
            cli_path: None,
            cli_moved: Vec::new(),
            home,
        }
    }

    /// Replaces the `%APPDATA%` root (tests).
    pub fn with_appdata(mut self, appdata: impl Into<PathBuf>) -> Self {
        self.appdata = appdata.into();
        self
    }

    /// Replaces the `$DSH_HOME` root (tests).
    pub fn with_dsh_home(mut self, dsh_home: impl Into<PathBuf>) -> Self {
        self.dsh_home = dsh_home.into();
        self
    }

    /// Replaces the `$XDG_CONFIG_HOME` root (tests).
    pub fn with_config_home(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config_home = dir.into();
        self
    }

    /// Replaces the `$XDG_DATA_HOME` root (tests).
    pub fn with_data_home(mut self, dir: impl Into<PathBuf>) -> Self {
        self.data_home = dir.into();
        self
    }

    /// Replaces the `$CODEX_HOME` root (tests).
    pub fn with_codex_home(mut self, dir: impl Into<PathBuf>) -> Self {
        self.codex_home = dir.into();
        self
    }

    /// Replaces the `$STRATA_HOME` root (tests).
    pub fn with_strata_home(mut self, dir: impl Into<PathBuf>) -> Self {
        self.strata_home = dir.into();
        self
    }

    /// Searches external CLIs on `path` only (tests).
    pub fn with_cli_path(mut self, path: impl Into<OsString>) -> Self {
        self.cli_path = Some(path.into());
        self
    }

    /// Where external CLIs are searched: the process's `PATH` and
    /// `PATHEXT`, or the test path of [`Paths::with_cli_path`].
    pub fn cli_search(&self) -> crate::cli::SearchEnv {
        let mut env = crate::cli::SearchEnv::from_process();
        if let Some(p) = &self.cli_path {
            env.path = p.clone();
        }
        env
    }

    /// `true` for a fake home (`ACM_HOME` or a test).
    pub fn isolated(&self) -> bool {
        self.isolated
    }

    /// Environment for external CLIs.
    ///
    /// With a fake home the environment starts empty (only what programs
    /// need to start, [`crate::cli::KEPT_VARS`]), so nothing about accounts
    /// or a running session is passed on, and every place the CLIs keep
    /// settings, caches and logs (and `gh`'s, which Copilot starts) is
    /// moved under the fake home. The system's key store is shared even
    /// then, so two more doors are closed (stage M): the git the CLIs start
    /// reads no system settings (`GIT_CONFIG_NOSYSTEM=1`: no
    /// `credential.helper=manager` of Git for Windows), and the folder of
    /// `gh` is left out of their `PATH` ([`crate::cli::ChildEnv::path_exclude`]).
    /// With the real home, the CLIs run with acm's environment as it is
    /// (they must find their own sign-in), except their auto-update, which
    /// is turned off.
    pub fn cli_env(&self) -> crate::cli::ChildEnv {
        let mut v: Vec<(String, OsString)> = vec![
            ("COPILOT_AUTO_UPDATE".into(), "false".into()),
            ("DISABLE_AUTOUPDATER".into(), "1".into()),
        ];
        if self.isolated {
            let h = |p: PathBuf| p.into_os_string();
            v.extend([
                ("USERPROFILE".into(), h(self.home.clone())),
                ("HOME".into(), h(self.home.clone())),
                ("APPDATA".into(), h(self.appdata.clone())),
                ("LOCALAPPDATA".into(), h(self.local_appdata.clone())),
                ("CLAUDE_CONFIG_DIR".into(), h(self.claude_dir())),
                ("COPILOT_HOME".into(), h(self.copilot_dir())),
                ("COPILOT_CACHE_HOME".into(), h(self.copilot_cache())),
                ("XDG_CONFIG_HOME".into(), h(self.config_home.clone())),
                ("XDG_DATA_HOME".into(), h(self.data_home.clone())),
                ("CODEX_HOME".into(), h(self.codex_home.clone())),
                // Copilot starts `gh` (measured): its settings and sign-in
                // stay under the fake home too (gh's own default place).
                ("GH_CONFIG_DIR".into(), h(self.appdata.join("GitHub CLI"))),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ]);
        }
        crate::cli::ChildEnv {
            clear: self.isolated,
            vars: v,
            path_exclude: if self.isolated {
                self.gh_folders()
            } else {
                Vec::new()
            },
            ..crate::cli::ChildEnv::default()
        }
    }

    /// Variables, set in acm's environment, that move where a CLI keeps
    /// its settings away from where acm reads them (`CLAUDE_CONFIG_DIR` for
    /// `claude`, `COPILOT_HOME` for `copilot`). Always empty for a fake
    /// home, where acm sets them itself ([`Paths::cli_env`]).
    pub fn cli_moved(&self, program: &str) -> Option<&'static str> {
        if self.isolated {
            return None;
        }
        let var = match program {
            "claude" => CLAUDE_CONFIG_DIR_ENV,
            "copilot" => COPILOT_HOME_ENV,
            _ => return None,
        };
        self.cli_moved.contains(&var).then_some(var)
    }

    /// Marks `var` as set in the environment ([`Paths::cli_moved`], tests).
    pub fn with_cli_moved(mut self, var: &'static str) -> Self {
        self.isolated = false;
        self.cli_moved.push(var);
        self
    }

    /// Replaces the `%LOCALAPPDATA%` root (tests).
    pub fn with_local_appdata(mut self, dir: impl Into<PathBuf>) -> Self {
        self.local_appdata = dir.into();
        self
    }

    /// Sets the `$XDG_STATE_HOME` root (tests).
    pub fn with_state_home(mut self, dir: impl Into<PathBuf>) -> Self {
        self.state_home = Some(dir.into());
        self
    }

    /// Environment for git (P5).
    ///
    /// For the real home, git runs with acm's environment (it must use the
    /// person's own settings: line endings, credentials, ssh), less
    /// [`GIT_ENV_REMOVED`] and [`GIT_ENV_REMOVED_PREFIXES`]. For a fake
    /// home it starts empty ([`crate::cli::KEPT_VARS`]) with the fake home
    /// as `HOME`, no system settings and `<fake home>/.gitconfig` as the
    /// global ones. Either way git never prompts (`GIT_TERMINAL_PROMPT=0`,
    /// no credential window, no ssh askpass), speaks English on stderr
    /// (`LC_ALL=C`, so its messages can be told apart), never fetches an
    /// object it lacks from a partial clone's remote on its own
    /// (`GIT_NO_LAZY_FETCH=1`, Git 2.45 and later; acm does not update a
    /// partial clone anyway) and, while it only reads, takes no optional
    /// locks.
    pub fn git_env(&self, phase: GitPhase) -> crate::cli::ChildEnv {
        let mut vars: Vec<(String, OsString)> = vec![
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GCM_INTERACTIVE".into(), "never".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("LC_ALL".into(), "C".into()),
            ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        ];
        if phase == GitPhase::Read {
            vars.push(("GIT_OPTIONAL_LOCKS".into(), "0".into()));
        }
        if self.isolated {
            // git does not read its settings under a `\\?\` home (measured
            // with Git 2.53: "unknown error occurred while reading the
            // configuration files"), so a canonical fake home goes without it.
            let h = |p: PathBuf| match p.to_str() {
                Some(s) if s.starts_with(r"\\?\") => {
                    OsString::from(crate::scan::util::strip_verbatim(s))
                }
                _ => p.into_os_string(),
            };
            vars.extend([
                ("USERPROFILE".into(), h(self.home.clone())),
                ("HOME".into(), h(self.home.clone())),
                ("APPDATA".into(), h(self.appdata.clone())),
                ("LOCALAPPDATA".into(), h(self.local_appdata.clone())),
                ("XDG_CONFIG_HOME".into(), h(self.config_home.clone())),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                ("GIT_CONFIG_GLOBAL".into(), h(self.home.join(".gitconfig"))),
            ]);
            return crate::cli::ChildEnv {
                clear: true,
                vars,
                ..crate::cli::ChildEnv::default()
            };
        }
        crate::cli::ChildEnv {
            clear: false,
            vars,
            remove: GIT_ENV_REMOVED.iter().map(|s| s.to_string()).collect(),
            remove_prefixes: GIT_ENV_REMOVED_PREFIXES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            cwd: None,
            path_exclude: Vec::new(),
        }
    }

    /// Environment for the marketplace commands of the official CLIs
    /// (stage M: `plugin marketplace add|remove|list`): [`Paths::cli_env`],
    /// less what git must never get ([`GIT_ENV_REMOVED`] and
    /// [`GIT_ENV_REMOVED_PREFIXES`], as for [`Paths::git_env`]: the CLIs
    /// clone with git), and git that never prompts (no terminal prompt, no
    /// credential window, no ssh askpass) and does not look for a
    /// repository above `~/.acm` (the home may be a working tree). `claude`
    /// also gets what every `claude` acm starts gets
    /// ([`crate::update::CLAUDE_ENV`]).
    pub fn market_cli_env(&self, program: &str) -> crate::cli::ChildEnv {
        let mut env = self.cli_env();
        env.remove = GIT_ENV_REMOVED.iter().map(|s| s.to_string()).collect();
        env.remove_prefixes = GIT_ENV_REMOVED_PREFIXES
            .iter()
            .map(|s| s.to_string())
            .collect();
        let ceiling = crate::scan::util::strip_verbatim(&self.state_dir().to_string_lossy()).into();
        env.vars.extend([
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GCM_INTERACTIVE".into(), "never".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("GIT_CEILING_DIRECTORIES".into(), ceiling),
        ]);
        crate::update::add_claude_env(&mut env, program);
        env
    }

    /// The folders of the search path that hold `gh` (Copilot starts it;
    /// it would hand over the real sign-in from the system's key store):
    /// left out of the `PATH` of a CLI started for a fake home. A folder
    /// that also holds `node` or `git` stays (the CLIs need them), and the
    /// log says so.
    fn gh_folders(&self) -> Vec<PathBuf> {
        let exe = |name: &str| {
            if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            }
        };
        let search = self.cli_search();
        let display = crate::scan::util::Display::new(&self.home);
        let mut out = Vec::new();
        for dir in std::env::split_paths(&search.path).filter(|d| d.is_absolute()) {
            if !dir.join(exe("gh")).is_file() {
                continue;
            }
            if dir.join(exe("node")).is_file() || dir.join(exe("git")).is_file() {
                log::info!(
                    "gh のフォルダーに node か git もあるため、CLI の PATH から外しません: {}",
                    crate::scan::util::mask_user_dirs(&display.path(&dir))
                );
                continue;
            }
            if !out
                .iter()
                .any(|d: &PathBuf| crate::safefs::normalize(d) == crate::safefs::normalize(&dir))
            {
                out.push(dir);
            }
        }
        out
    }

    /// Folders the upward search for `.git` (P5) never reaches: it looks
    /// at `<folder>/.git` only below all of these, and stops there. The
    /// home, the OS's own home (always, even for a fake home: a test must
    /// never look at the real profile's `.git`) and, for a fake home, the
    /// folder that holds it (a test's temporary folder).
    ///
    /// Each is given as written and as resolved (links, junctions and 8.3
    /// names followed): the search starts from a resolved folder, and a
    /// profile reached through a junction is still the profile. For a fake
    /// home the OS's home stays as written (nothing of the real profile is
    /// opened; the search stays inside the fake home's folder anyway).
    pub fn git_search_ceilings(&self) -> Vec<PathBuf> {
        let mut mine = vec![self.home.clone()];
        let os = std::env::home_dir().filter(|p| !p.as_os_str().is_empty());
        if self.isolated {
            if let Some(parent) = self.home.parent() {
                mine.push(parent.to_path_buf());
            }
        } else {
            mine.extend(os.clone());
        }
        let mut out = written_and_resolved(mine);
        if self.isolated
            && let Some(os) = os
            && !out
                .iter()
                .any(|q| crate::safefs::normalize(q) == crate::safefs::normalize(&os))
        {
            out.push(os);
        }
        out
    }

    /// For a fake home, the folders the upward search for `.git` stays
    /// strictly inside: the one that holds the fake home (a test's
    /// temporary folder), as written and as resolved. Empty when it has no
    /// parent (nothing is searched then). `None` for the real home.
    pub fn git_search_within(&self) -> Option<Vec<PathBuf>> {
        if !self.isolated {
            return None;
        }
        Some(written_and_resolved(
            self.home
                .parent()
                .map(Path::to_path_buf)
                .into_iter()
                .collect(),
        ))
    }

    /// Home root (`~`, or `ACM_HOME`).
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `%APPDATA%` (or its replacement).
    pub fn appdata(&self) -> &Path {
        &self.appdata
    }

    /// `$DSH_HOME` (or its replacement).
    pub fn dsh_home(&self) -> &Path {
        &self.dsh_home
    }

    /// `~/.acm`: lock, server state, logs, later cache/backups/disabled.
    pub fn state_dir(&self) -> PathBuf {
        self.home.join(STATE_DIR_NAME)
    }

    /// `~/.acm/server.json`: `{pid, port, relaunch_secret}` of the running instance.
    pub fn server_json(&self) -> PathBuf {
        self.state_dir().join("server.json")
    }

    /// `~/.acm/prefs.json`: what the screen remembers between runs (the
    /// language, the kind tab and the sort orders).
    pub fn prefs_json(&self) -> PathBuf {
        self.state_dir().join("prefs.json")
    }

    /// `~/.acm/server.lock`: OS file lock held by the running instance.
    pub fn server_lock(&self) -> PathBuf {
        self.state_dir().join("server.lock")
    }

    /// `~/.acm/cache`: marketplace responses (one folder per source).
    pub fn cache_dir(&self) -> PathBuf {
        self.state_dir().join("cache")
    }

    /// `~/.acm/cache/updates.json`: the results of the update checks (P5;
    /// codes and versions only, no sentences).
    pub fn updates_state(&self) -> PathBuf {
        self.cache_dir().join("updates.json")
    }

    /// `~/.acm/run`: the empty folder the official CLIs start in for an
    /// update (not the home: they would take it as a project).
    pub fn run_dir(&self) -> PathBuf {
        self.state_dir().join("run")
    }

    /// `~/.acm/no-hooks`: the empty folder git looks for hooks in
    /// (`core.hooksPath`, P5), so that no hook runs; acm makes it, and
    /// starts no git while it is not an empty folder of its own.
    pub fn git_no_hooks_dir(&self) -> PathBuf {
        self.state_dir().join("no-hooks")
    }

    /// `~/.acm/backups`: one folder per applied write (`<id>/manifest.json`
    /// and the files as they were before).
    pub fn backups_dir(&self) -> PathBuf {
        self.state_dir().join("backups")
    }

    /// `~/.acm/disabled`: what acm moved aside to switch it off.
    pub fn disabled_dir(&self) -> PathBuf {
        self.state_dir().join("disabled")
    }

    /// `~/.acm/disabled/ledger.json`: where each moved item came from.
    pub fn ledger_file(&self) -> PathBuf {
        self.disabled_dir().join("ledger.json")
    }

    /// `~/.acm/acm.log`: log file used by release builds.
    pub fn log_file(&self) -> PathBuf {
        self.state_dir().join("acm.log")
    }

    // ---- Claude Code ---------------------------------------------------------

    /// `~/.claude`
    pub fn claude_dir(&self) -> PathBuf {
        self.home.join(".claude")
    }

    /// `~/.claude.json`: user/local MCP servers (and account data acm never uses).
    pub fn claude_json(&self) -> PathBuf {
        self.home.join(".claude.json")
    }

    /// `~/.claude/settings.json` (`enabledPlugins`, `skillOverrides`).
    pub fn claude_settings(&self) -> PathBuf {
        self.claude_dir().join("settings.json")
    }

    /// `~/.claude/skills`
    pub fn claude_skills(&self) -> PathBuf {
        self.claude_dir().join("skills")
    }

    /// `~/.claude/agents`
    pub fn claude_agents(&self) -> PathBuf {
        self.claude_dir().join("agents")
    }

    /// `~/.claude/commands`
    pub fn claude_commands(&self) -> PathBuf {
        self.claude_dir().join("commands")
    }

    /// `~/.claude/plugins/installed_plugins.json`
    pub fn claude_installed_plugins(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("installed_plugins.json")
    }

    /// `~/.claude/plugins/known_marketplaces.json`
    pub fn claude_known_marketplaces(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("known_marketplaces.json")
    }

    /// `~/.claude/plugins/plugin-catalog-cache.json`: Claude Code's catalog of
    /// the official marketplace (versions, install counts).
    pub fn claude_plugin_catalog(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("plugin-catalog-cache.json")
    }

    /// `~/.claude/plugins/plugin-directory-marketplace.json`: whether the
    /// built-in Anthropic directory is switched on (`{"enabled":false}`
    /// when off; stage M, measured with Claude Code 2.1.310).
    pub fn claude_plugin_directory_state(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("plugin-directory-marketplace.json")
    }

    /// `~/.claude/plugins/plugin-directory-cache-v2.json`: Claude Code's
    /// cache of the built-in directory (its shape is not documented; acm
    /// reads its time only).
    pub fn claude_plugin_directory_cache(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("plugin-directory-cache-v2.json")
    }

    /// `~/.claude/plugins/known_marketplaces_claudeai.json`: marketplaces
    /// synced from claude.ai (acm only says that it is there).
    pub fn claude_known_marketplaces_claudeai(&self) -> PathBuf {
        self.claude_dir()
            .join("plugins")
            .join("known_marketplaces_claudeai.json")
    }

    /// `~/.claude/.credentials.json` (never read).
    pub fn claude_credentials(&self) -> PathBuf {
        self.claude_dir().join(".credentials.json")
    }

    // ---- Copilot ---------------------------------------------------------------

    /// `~/.copilot`
    pub fn copilot_dir(&self) -> PathBuf {
        self.home.join(".copilot")
    }

    /// `~/.copilot/skills`
    pub fn copilot_skills(&self) -> PathBuf {
        self.copilot_dir().join("skills")
    }

    /// `~/.copilot/agents`
    pub fn copilot_agents(&self) -> PathBuf {
        self.copilot_dir().join("agents")
    }

    /// `~/.copilot/mcp-config.json`
    pub fn copilot_mcp_config(&self) -> PathBuf {
        self.copilot_dir().join("mcp-config.json")
    }

    /// `~/.copilot/settings.json` (`enabledPlugins`, `disabledSkills`).
    pub fn copilot_settings(&self) -> PathBuf {
        self.copilot_dir().join("settings.json")
    }

    /// `~/.copilot/installed-plugins`
    pub fn copilot_installed_plugins(&self) -> PathBuf {
        self.copilot_dir().join("installed-plugins")
    }

    /// `~/.copilot/config.json`: application state including auth (never read).
    pub fn copilot_config(&self) -> PathBuf {
        self.copilot_dir().join("config.json")
    }

    /// `$COPILOT_CACHE_HOME` (`%LOCALAPPDATA%/copilot`): Copilot's platform
    /// cache, which holds the copies of registered marketplaces.
    pub fn copilot_cache(&self) -> PathBuf {
        self.copilot_cache
            .clone()
            .unwrap_or_else(|| self.local_appdata.join("copilot"))
    }

    /// `$COPILOT_CACHE_HOME/marketplaces`: one copy (git clone) per marketplace.
    pub fn copilot_marketplaces(&self) -> PathBuf {
        self.copilot_cache().join("marketplaces")
    }

    /// `$COPILOT_CACHE_HOME/marketplaces/freshness.json`: when Copilot
    /// last fetched each copy (`{"<copy's absolute path>": epoch ms}`;
    /// measured with 1.0.114, not documented).
    pub fn copilot_freshness(&self) -> PathBuf {
        self.copilot_marketplaces().join("freshness.json")
    }

    /// `%APPDATA%/Code/User/mcp.json`: VS Code's user MCP servers (read for Copilot).
    pub fn vscode_mcp(&self) -> PathBuf {
        self.appdata.join("Code").join("User").join("mcp.json")
    }

    // ---- Shared skills and the other harnesses ---------------------------------

    /// `~/.agents/skills`: skill folder shared by several harnesses.
    pub fn shared_skills(&self) -> PathBuf {
        self.home.join(".agents").join("skills")
    }

    /// The skills tool's lock file (install sources of shared skills):
    /// `$XDG_STATE_HOME/skills/.skill-lock.json` when that variable is set
    /// for the real home (as the skills tool does), else
    /// `~/.agents/.skill-lock.json`. A fake home always uses the latter.
    pub fn skill_lock(&self) -> PathBuf {
        match &self.state_home {
            Some(s) => s.join("skills").join(".skill-lock.json"),
            None => self.default_skill_lock(),
        }
    }

    /// `~/.agents/.skill-lock.json`, wherever [`Paths::skill_lock`] is.
    pub fn default_skill_lock(&self) -> PathBuf {
        self.home.join(".agents").join(".skill-lock.json")
    }

    /// Every place a lock file may be ([`Paths::skill_lock`] first): two
    /// when `$XDG_STATE_HOME` is set (acm refuses to update when both
    /// exist, since it cannot tell which one the skills tool uses).
    pub fn skill_lock_locations(&self) -> Vec<PathBuf> {
        let mut out = vec![self.skill_lock()];
        let default = self.default_skill_lock();
        if crate::safefs::normalize(&out[0]) != crate::safefs::normalize(&default) {
            out.push(default);
        }
        out
    }

    // ---- OpenCode ----------------------------------------------------------------

    /// `$XDG_CONFIG_HOME/opencode` (`~/.config/opencode`).
    pub fn opencode_dir(&self) -> PathBuf {
        self.config_home.join("opencode")
    }

    /// Global config files in load order (a later file wins): `opencode.json`,
    /// then `opencode.jsonc`.
    pub fn opencode_configs(&self) -> [PathBuf; 2] {
        let d = self.opencode_dir();
        [d.join("opencode.json"), d.join("opencode.jsonc")]
    }

    /// `$XDG_DATA_HOME/opencode/auth.json` (`~/.local/share/...`): OpenCode's
    /// provider keys (never read).
    pub fn opencode_auth(&self) -> PathBuf {
        self.data_home.join("opencode").join("auth.json")
    }

    // ---- Codex -------------------------------------------------------------------

    /// `$CODEX_HOME` (`~/.codex`).
    pub fn codex_dir(&self) -> PathBuf {
        self.codex_home.clone()
    }

    /// `$CODEX_HOME/config.toml`
    pub fn codex_config(&self) -> PathBuf {
        self.codex_home.join("config.toml")
    }

    /// `$CODEX_HOME/skills` (deprecated user skill folder, still read by Codex).
    pub fn codex_skills(&self) -> PathBuf {
        self.codex_home.join("skills")
    }

    /// `$CODEX_HOME/prompts` (custom prompts: deprecated, still documented).
    pub fn codex_prompts(&self) -> PathBuf {
        self.codex_home.join("prompts")
    }

    /// `$CODEX_HOME/agents` (custom agents, one TOML file each).
    pub fn codex_agents(&self) -> PathBuf {
        self.codex_home.join("agents")
    }

    /// `$CODEX_HOME/plugins/cache` (`<marketplace>/<plugin>/<version>/`).
    pub fn codex_plugin_cache(&self) -> PathBuf {
        self.codex_home.join("plugins").join("cache")
    }

    /// `$CODEX_HOME/auth.json` (never read).
    pub fn codex_auth(&self) -> PathBuf {
        self.codex_home.join("auth.json")
    }

    /// `$CODEX_HOME/.tmp/marketplaces`: Codex's clones of the git
    /// marketplaces of `config.toml` (`<name>/`).
    pub fn codex_installed_marketplaces(&self) -> PathBuf {
        self.codex_home.join(".tmp").join("marketplaces")
    }

    /// `$CODEX_HOME/.tmp/plugins`: the curated marketplace Codex syncs
    /// itself (its default; acm does not remove it).
    pub fn codex_curated(&self) -> PathBuf {
        self.codex_home.join(".tmp").join("plugins")
    }

    // ---- Personal marketplace (`~/.agents`) ---------------------------------------

    /// `~/.agents/plugins/marketplace.json`: the personal marketplace Codex
    /// reads besides `config.toml`. Codex finds the home through `HOME`,
    /// then `USERPROFILE`; this is acm's `~`.
    pub fn agents_personal_marketplace(&self) -> PathBuf {
        self.home
            .join(".agents")
            .join("plugins")
            .join("marketplace.json")
    }

    // ---- Strata (DeepSeek Harness) ------------------------------------------------

    /// `$DSH_HOME/skills`
    pub fn dsh_skills(&self) -> PathBuf {
        self.dsh_home.join("skills")
    }

    /// `$DSH_HOME/.credentials.yaml` (never read).
    pub fn dsh_credentials(&self) -> PathBuf {
        self.dsh_home.join(".credentials.yaml")
    }

    /// `$STRATA_HOME` (`~/.strata`): the Strata app's data.
    pub fn strata_home(&self) -> &Path {
        &self.strata_home
    }

    /// `$STRATA_HOME/data/state.json`: the app's settings, including
    /// Settings → Tools (`agentTools`). It holds keys too; only the tool list
    /// and the skill switches are deserialised.
    pub fn strata_state(&self) -> PathBuf {
        self.strata_home.join("data").join("state.json")
    }

    /// `$STRATA_HOME/data/skills`: skills written in the app's Skills page.
    pub fn strata_skills(&self) -> PathBuf {
        self.strata_home.join("data").join("skills")
    }

    /// `$STRATA_HOME/data/agent/home`: the `DSH_HOME` the app gives its agent.
    pub fn strata_agent_home(&self) -> PathBuf {
        self.strata_home.join("data").join("agent").join("home")
    }

    /// Files acm must never open. `.env` files are refused by name in
    /// [`crate::safefs`]. Default locations are listed as well as moved ones.
    pub fn denied_files(&self) -> Vec<PathBuf> {
        let mut out = vec![
            self.claude_credentials(),
            self.codex_auth(),
            self.home.join(".codex").join("auth.json"),
            self.dsh_credentials(),
            self.home.join(".dsh").join(".credentials.yaml"),
            self.strata_agent_home().join(".credentials.yaml"),
            self.copilot_config(),
            self.opencode_auth(),
            self.home
                .join(".local")
                .join("share")
                .join("opencode")
                .join("auth.json"),
        ];
        out.sort();
        out.dedup();
        out
    }

    /// Creates `~/.acm` if it does not exist.
    pub fn ensure_state_dir(&self) -> std::io::Result<PathBuf> {
        let dir = self.state_dir();
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acm_home_overrides_os_home() {
        let p =
            Paths::resolve_with(Some("fake-home".into()), || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("fake-home"));
        assert_eq!(p.state_dir(), Path::new("fake-home").join(".acm"));
        assert_eq!(
            p.server_json(),
            Path::new("fake-home").join(".acm").join("server.json")
        );
        assert_eq!(
            p.prefs_json(),
            Path::new("fake-home").join(".acm").join("prefs.json")
        );
        assert_eq!(
            p.log_file(),
            Path::new("fake-home").join(".acm").join("acm.log")
        );
    }

    #[test]
    fn derived_roots_follow_the_home() {
        let p = Paths::from_home("h");
        assert_eq!(p.appdata(), Path::new("h").join("AppData").join("Roaming"));
        assert_eq!(p.dsh_home(), Path::new("h").join(".dsh"));
        assert_eq!(
            p.vscode_mcp(),
            Path::new("h")
                .join("AppData")
                .join("Roaming")
                .join("Code")
                .join("User")
                .join("mcp.json")
        );
        let p = p.with_appdata("ad").with_dsh_home("dsh");
        assert_eq!(
            p.vscode_mcp(),
            Path::new("ad").join("Code").join("User").join("mcp.json")
        );
        assert_eq!(
            p.dsh_credentials(),
            Path::new("dsh").join(".credentials.yaml")
        );
        assert_eq!(p.claude_json(), Path::new("h").join(".claude.json"));
        assert_eq!(
            p.shared_skills(),
            Path::new("h").join(".agents").join("skills")
        );
        assert_eq!(
            p.opencode_dir(),
            Path::new("h").join(".config").join("opencode")
        );
        assert_eq!(
            p.codex_config(),
            Path::new("h").join(".codex").join("config.toml")
        );
        assert_eq!(
            p.strata_state(),
            Path::new("h")
                .join(".strata")
                .join("data")
                .join("state.json")
        );
        let p = p
            .with_config_home("xdg")
            .with_codex_home("cx")
            .with_strata_home("st");
        assert_eq!(p.opencode_dir(), Path::new("xdg").join("opencode"));
        assert_eq!(p.codex_auth(), Path::new("cx").join("auth.json"));
        let denied = p.denied_files();
        assert!(denied.contains(&Path::new("cx").join("auth.json")));
        assert!(denied.contains(&Path::new("h").join(".codex").join("auth.json")));
        assert!(
            denied.contains(
                &Path::new("st")
                    .join("data")
                    .join("agent")
                    .join("home")
                    .join(".credentials.yaml")
            )
        );
    }

    /// Moved roots add their credential files; the default locations stay
    /// denied too.
    #[test]
    fn moved_roots_keep_both_credential_locations() {
        let p = Paths::from_home("h")
            .with_dsh_home("dsh")
            .with_data_home("xdg-data");
        let denied = p.denied_files();
        for f in [
            Path::new("dsh").join(".credentials.yaml"),
            Path::new("h").join(".dsh").join(".credentials.yaml"),
            Path::new("xdg-data").join("opencode").join("auth.json"),
            Path::new("h")
                .join(".local")
                .join("share")
                .join("opencode")
                .join("auth.json"),
        ] {
            assert!(denied.contains(&f), "{f:?} missing from {denied:?}");
        }
        // Under the fake home, the data root is derived from it.
        assert_eq!(
            Paths::from_home("h").opencode_auth(),
            Path::new("h")
                .join(".local")
                .join("share")
                .join("opencode")
                .join("auth.json")
        );
    }

    #[test]
    fn empty_acm_home_falls_back_to_os_home() {
        let p = Paths::resolve_with(Some("".into()), || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("real"));
    }

    #[test]
    fn unset_acm_home_uses_os_home() {
        let p = Paths::resolve_with(None, || Some(PathBuf::from("real"))).unwrap();
        assert_eq!(p.home(), Path::new("real"));
    }

    #[test]
    fn no_home_is_an_error() {
        assert!(matches!(
            Paths::resolve_with(None, || None),
            Err(PathsError::NoHome)
        ));
    }

    #[test]
    fn ensure_state_dir_creates_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::from_home(tmp.path());
        let dir = p.ensure_state_dir().unwrap();
        assert!(dir.is_dir());
        assert_eq!(dir, tmp.path().join(".acm"));
    }
}
