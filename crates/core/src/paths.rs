//! Path table for acm.
//!
//! Every path acm touches is derived from a single "home" root. The root is the
//! user's home directory, or the value of the `ACM_HOME` environment variable when
//! it is set and non-empty. Tests point `ACM_HOME` (or [`Paths::from_home`]) at a
//! temporary fake home so that nothing in the real profile is read or written.
//!
//! The harness path table (Claude Code, Copilot, the shared skill folder and the
//! home directories used to detect OpenCode, Codex and Strata) lives here too.
//! Two more roots exist besides home:
//!
//! * `%APPDATA%` (VS Code's user settings). When `ACM_HOME` is set it becomes
//!   `<ACM_HOME>/AppData/Roaming`, so a fake home never reaches the real profile.
//! * `$DSH_HOME` (Strata). With `ACM_HOME` set it is `<ACM_HOME>/.dsh`; otherwise
//!   `DSH_HOME` when set, else `~/.dsh`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Environment variable that replaces the home root for all paths.
pub const ACM_HOME_ENV: &str = "ACM_HOME";

/// Environment variable of Strata's (DeepSeek Harness) home.
pub const DSH_HOME_ENV: &str = "DSH_HOME";

/// Name of the state directory under the home root.
pub const STATE_DIR_NAME: &str = ".acm";

#[derive(Debug, thiserror::Error)]
pub enum PathsError {
    #[error("ホームディレクトリが見つかりません(ACM_HOME も未設定です)")]
    NoHome,
}

/// Resolved path table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
    appdata: PathBuf,
    dsh_home: PathBuf,
}

/// An absolute path from a non-empty environment value.
fn env_dir(value: Option<OsString>) -> Option<PathBuf> {
    value
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

impl Paths {
    /// Resolves the home root from `ACM_HOME`, falling back to the OS home dir.
    /// Without `ACM_HOME`, `%APPDATA%` and `$DSH_HOME` come from the environment.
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
            .ok_or(PathsError::NoHome)
    }

    /// Builds the table from an explicit home root. `%APPDATA%` and `$DSH_HOME`
    /// are derived from it (see the module docs).
    pub fn from_home(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self {
            appdata: home.join("AppData").join("Roaming"),
            dsh_home: home.join(".dsh"),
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

    /// `~/.acm/server.lock`: OS file lock held by the running instance.
    pub fn server_lock(&self) -> PathBuf {
        self.state_dir().join("server.lock")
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

    /// `%APPDATA%/Code/User/mcp.json`: VS Code's user MCP servers (read for Copilot).
    pub fn vscode_mcp(&self) -> PathBuf {
        self.appdata.join("Code").join("User").join("mcp.json")
    }

    // ---- Shared skills and the other harnesses ---------------------------------

    /// `~/.agents/skills`: skill folder shared by several harnesses.
    pub fn shared_skills(&self) -> PathBuf {
        self.home.join(".agents").join("skills")
    }

    /// `~/.agents/.skill-lock.json`: install sources of shared skills.
    pub fn skill_lock(&self) -> PathBuf {
        self.home.join(".agents").join(".skill-lock.json")
    }

    /// `~/.config/opencode`
    pub fn opencode_dir(&self) -> PathBuf {
        self.home.join(".config").join("opencode")
    }

    /// `~/.codex`
    pub fn codex_dir(&self) -> PathBuf {
        self.home.join(".codex")
    }

    /// `~/.codex/auth.json` (never read).
    pub fn codex_auth(&self) -> PathBuf {
        self.codex_dir().join("auth.json")
    }

    /// `$DSH_HOME/.credentials.yaml` (never read).
    pub fn dsh_credentials(&self) -> PathBuf {
        self.dsh_home.join(".credentials.yaml")
    }

    /// Files acm must never open. `.env` files are refused by name in
    /// [`crate::safefs`].
    pub fn denied_files(&self) -> [PathBuf; 4] {
        [
            self.claude_credentials(),
            self.codex_auth(),
            self.dsh_credentials(),
            self.copilot_config(),
        ]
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
