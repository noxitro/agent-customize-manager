//! The real `claude` and `copilot` CLIs, pointed at a fake home. These run
//! only when chosen with `ACM_TEST_REAL_CLI=1`; a plain `cargo test` never
//! starts them (the stand-ins of `cli_plugins.rs` cover the same steps).
//!
//! What they touch: the files the CLIs write stay in the fake home (acm
//! starts them with an emptied environment and `CLAUDE_CONFIG_DIR`,
//! `COPILOT_HOME`, `USERPROFILE`, `APPDATA`, ... under it: see
//! `Paths::cli_env`), and the fake home is deleted at the end, passed or
//! failed. They are not offline: `copilot plugin ...` connects to the
//! network (measured: every one of these commands opened HTTPS
//! connections and started `gh`). A CLI that is not installed is skipped.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use acm_core::cli::{self, RunLimits};
use acm_core::model::Kind;
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::write::engine::{self, Hooks};
use acm_core::write::toggle::{self, Request};

/// Variable that chooses these tests.
const CHOOSE: &str = "ACM_TEST_REAL_CLI";

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// The fake home, deleted when the test ends (also when it fails): the
/// CLIs may leave sign-in or account data there.
struct FakeHome(PathBuf);

impl Drop for FakeHome {
    fn drop(&mut self) {
        // Something a CLI started may still hold a file for a moment.
        for _ in 0..40 {
            if !self.0.exists() || fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("the fake home could not be deleted: {}", self.0.display());
    }
}

/// `None` (skipped) unless chosen; a fake home whose CLIs come from the
/// process's `PATH`.
fn home() -> Option<(FakeHome, Paths)> {
    if std::env::var(CHOOSE).as_deref() != Ok("1") {
        eprintln!("the real CLIs run only with {CHOOSE}=1: skipped");
        return None;
    }
    let dir = tempfile::tempdir().unwrap().keep();
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let paths = Paths::from_home(&home).with_cli_path(std::env::var_os("PATH").unwrap_or_default());
    Some((FakeHome(dir), paths))
}

fn found(paths: &Paths, name: &str) -> bool {
    let ok = cli::resolve_in(name, &paths.cli_search()).is_ok();
    if !ok {
        eprintln!("{name} is not installed: skipped");
    }
    ok
}

/// No account of the person running the tests reached the fake home
/// (acm passes no account or session variables to the CLIs).
fn no_account_in(paths: &Paths) {
    let f = paths.claude_json();
    if let Ok(text) = fs::read_to_string(&f) {
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        for key in ["oauthAccount", "primaryApiKey"] {
            assert!(v.get(key).is_none(), "{key} in the fake ~/.claude.json");
        }
    }
}

fn switch(paths: &Paths, name: &str, on: bool) {
    let r = scan::scan(paths);
    let a = r
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}: {:?}", r.harnesses));
    assert!(a.readers[0].switchable, "{:?}", a.readers[0].reason);
    let p = toggle::plan_toggle(
        paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: None,
        },
    )
    .unwrap();
    let hooks = Hooks {
        cli_timeout: Some(Duration::from_secs(120)),
        ..Hooks::default()
    };
    engine::apply(paths, &p, &hooks).unwrap_or_else(|e| panic!("{name} {on}: {e}"));
    let r = scan::scan(paths);
    let a = r
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap();
    assert_eq!(a.readers[0].enabled, Some(on), "{name}");
}

#[test]
fn real_claude_cli_switches_a_plugin_in_a_fake_home() {
    let Some((_home, paths)) = home() else {
        return;
    };
    if !found(&paths, "claude") {
        return;
    }
    let c = paths.claude_dir();
    let market = c.join("plugins/marketplaces/market");
    let install = c.join("plugins/cache/market/demo/1.0.0");
    write(
        &c.join("settings.json"),
        "{\n  \"enabledPlugins\": {\n    \"demo@market\": true\n  }\n}\n",
    );
    write(
        &install.join(".claude-plugin/plugin.json"),
        r#"{"name":"demo","version":"1.0.0","description":"demo"}"#,
    );
    write(
        &market.join(".claude-plugin/marketplace.json"),
        r#"{"name":"market","owner":{"name":"x"},"plugins":[{"name":"demo","source":"./plugins/demo","description":"demo"}]}"#,
    );
    write(
        &c.join("plugins/installed_plugins.json"),
        &serde_json::json!({"version": 2, "plugins": {"demo@market": [{
            "scope": "user", "installPath": install, "version": "1.0.0",
            "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z"}]}})
        .to_string(),
    );
    write(
        &c.join("plugins/known_marketplaces.json"),
        &serde_json::json!({"market": {"source": {"source": "directory", "path": market},
            "installLocation": market, "lastUpdated": "2026-01-01T00:00:00.000Z"}})
        .to_string(),
    );
    switch(&paths, "demo", false);
    switch(&paths, "demo", true);
    no_account_in(&paths);
}

#[test]
fn real_copilot_cli_switches_a_plugin_in_a_fake_home() {
    let Some((home, paths)) = home() else {
        return;
    };
    if !found(&paths, "copilot") {
        return;
    }
    // A local marketplace, added and installed with the CLI itself (in the
    // fake home).
    let mkt = home.0.join("mkt");
    write(
        &mkt.join(".github/plugin/marketplace.json"),
        r#"{"name":"localmkt","owner":{"name":"x"},"plugins":[{"name":"probe-plugin","source":"./plugins/probe-plugin","description":"probe","version":"0.1.0"}]}"#,
    );
    write(
        &mkt.join("plugins/probe-plugin/plugin.json"),
        r#"{"name":"probe-plugin","description":"probe","version":"0.1.0"}"#,
    );
    fs::create_dir_all(paths.copilot_dir()).unwrap();
    let setup = |args: &[&str]| {
        let out = cli::run(
            "copilot",
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            &paths.cli_search(),
            &paths.cli_env(),
            RunLimits {
                timeout: Duration::from_secs(180),
                ..RunLimits::default()
            },
        )
        .unwrap();
        assert_eq!(out.code, Some(0), "{args:?}: {out:?}");
    };
    setup(&["plugin", "marketplace", "add", &mkt.to_string_lossy()]);
    setup(&["plugin", "install", "probe-plugin@localmkt"]);
    // A live marketplace plugin has no folder under installed-plugins: the
    // listing shows it from the record that acm reads, if any.
    let r = scan::scan(&paths);
    if !r
        .assets
        .iter()
        .any(|a| a.kind == Kind::Plugin && a.name == "probe-plugin")
    {
        // Make the installed folder acm lists (the CLI loads it from the
        // marketplace directory instead).
        write(
            &paths
                .copilot_installed_plugins()
                .join("localmkt/probe-plugin/plugin.json"),
            r#"{"name":"probe-plugin","description":"probe","version":"0.1.0"}"#,
        );
    }
    switch(&paths, "probe-plugin", false);
    switch(&paths, "probe-plugin", true);
}
