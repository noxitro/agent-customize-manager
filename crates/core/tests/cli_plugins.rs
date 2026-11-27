//! Plugin switches through the official CLIs (P4b), with stand-in commands
//! (`tests/cli_stub/stub.js` behind npm-style shims named `claude` and
//! `copilot`) on a test `PATH`. Nothing here starts the real CLIs.

mod cli_stub;
mod fixture;

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use acm_core::cli::{self, ResolveError, RunError, RunLimits};
use acm_core::model::{AssetsResponse, Kind};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::write::display;
use acm_core::write::engine::{self, Hooks, WriteError};
use acm_core::write::toggle::{self, PlanError, Request, valid_plugin_key};

struct Env {
    fx: fixture::Fixture,
    stub: PathBuf,
    paths: Paths,
}

/// The fixture with the stand-ins on its CLI path, and Claude Code plugins
/// whose names drive the stand-in's behaviour.
fn env() -> Env {
    let fx = fixture::build();
    let stub = fx.home.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = fx.paths.clone().with_cli_path(path);
    // More installed user plugins of the same marketplace.
    let file = paths.claude_installed_plugins();
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.claude_settings()).unwrap()).unwrap();
    for name in ["hang", "flood", "noop", "extra", "fail", "bad name", "-opt"] {
        let install = fx
            .home
            .join(".claude/plugins/cache/market")
            .join(name.replace(' ', "_"))
            .join("1.0.0");
        fs::create_dir_all(&install).unwrap();
        let key = format!("{name}@market");
        v["plugins"][&key] = serde_json::json!([{
            "scope": "user", "installPath": install, "version": "1.0.0",
            "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z"
        }]);
        settings["enabledPlugins"][&key] = serde_json::json!(true);
    }
    fs::write(&file, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    fs::write(
        paths.claude_settings(),
        serde_json::to_vec(&settings).unwrap(),
    )
    .unwrap();
    Env { fx, stub, paths }
}

fn find<'a>(r: &'a AssetsResponse, name: &str) -> &'a acm_core::model::Asset {
    r.assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}"))
}

fn plan(paths: &Paths, name: &str, on: bool) -> Result<engine::Plan, PlanError> {
    let r = scan::scan(paths);
    let a = find(&r, name);
    toggle::plan_toggle(
        paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: None,
        },
    )
}

fn quick() -> Hooks {
    Hooks {
        cli_timeout: Some(Duration::from_secs(20)),
        ..Hooks::default()
    }
}

// ---- the runner ----------------------------------------------------------------

/// Each argument reaches the command as it is: nothing is interpreted by a
/// shell (`&`, `%VAR%`, quotes, `^`, `|`).
#[test]
fn arguments_reach_the_command_without_a_shell() {
    let e = env();
    let tricky = vec![
        "echo".to_string(),
        "a&b".into(),
        "%PATH%".into(),
        "say \"hi\"".into(),
        "x^y|z".into(),
        "two words".into(),
    ];
    let out = cli::run(
        "claude",
        &tricky,
        &e.paths.cli_search(),
        &e.paths.cli_env(),
        RunLimits::default(),
    )
    .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    let got: Vec<String> =
        serde_json::from_slice(&fs::read(e.stub.join("node_modules/stub/args.json")).unwrap())
            .unwrap();
    assert_eq!(got, tricky[1..]);
}

/// Only allow-listed command names are started.
#[test]
fn only_allow_listed_commands_run() {
    let e = env();
    for name in ["powershell", "cmd", "node", "claude.cmd", "../claude"] {
        let err = cli::run(
            name,
            &[],
            &e.paths.cli_search(),
            &cli::ChildEnv::default(),
            RunLimits::default(),
        )
        .unwrap_err();
        assert!(
            matches!(err, RunError::Resolve(ResolveError::NotAllowed(_))),
            "{name}: {err:?}"
        );
    }
}

/// A command that does not end is stopped at the time limit.
#[test]
fn a_command_that_never_ends_is_stopped() {
    let e = env();
    let (tx, rx) = mpsc::channel();
    let search = e.paths.cli_search();
    let vars = e.paths.cli_env();
    let started = Instant::now();
    std::thread::spawn(move || {
        let r = cli::run(
            "claude",
            &["plugin".into(), "disable".into(), "hang@market".into()],
            &search,
            &vars,
            RunLimits {
                timeout: Duration::from_secs(2),
                ..RunLimits::default()
            },
        );
        let _ = tx.send(r);
    });
    let r = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the run returns once the time limit is reached");
    assert!(matches!(r, Err(RunError::Timeout(..))), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

/// Output beyond the cap is read and dropped.
#[test]
fn output_is_capped() {
    let e = env();
    let out = cli::run(
        "claude",
        &["plugin".into(), "disable".into(), "flood@market".into()],
        &e.paths.cli_search(),
        &e.paths.cli_env(),
        RunLimits {
            max_output: 4096,
            ..RunLimits::default()
        },
    )
    .unwrap();
    assert!(out.truncated);
    assert_eq!(out.stdout.len(), 4096);
}

/// The variables a started stand-in saw (`<cli> env NAME...`).
fn child_env(e: &Env, paths: &Paths, names: &[&str]) -> serde_json::Value {
    let mut args = vec!["env".to_string()];
    args.extend(names.iter().map(|s| s.to_string()));
    let out = cli::run(
        "claude",
        &args,
        &paths.cli_search(),
        &paths.cli_env(),
        RunLimits::default(),
    )
    .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    serde_json::from_slice(&fs::read(e.stub.join("node_modules/stub/env.json")).unwrap()).unwrap()
}

/// With a fake home, a started CLI sees an emptied environment: the
/// places it keeps settings, caches and data are under the fake home, and
/// nothing else of acm's environment (accounts, a running session) is
/// passed on.
#[test]
fn the_cli_environment_points_at_the_fake_home() {
    let e = env();
    // Set by cargo for the test process: it must not reach the child.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let names = [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "CLAUDE_CONFIG_DIR",
        "COPILOT_HOME",
        "COPILOT_CACHE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "CODEX_HOME",
        "CARGO_MANIFEST_DIR",
        "SystemRoot",
        "PATH",
        "COPILOT_AUTO_UPDATE",
    ];
    let got = child_env(&e, &e.paths, &names);
    let dir = |k: &str| PathBuf::from(got[k].as_str().unwrap_or_else(|| panic!("{k} unset")));
    let h = &e.fx.home;
    assert_eq!(dir("USERPROFILE"), *h);
    assert_eq!(dir("HOME"), *h);
    for k in names.iter().take(10) {
        assert!(dir(k).starts_with(h), "{k} outside the fake home");
    }
    assert_eq!(dir("APPDATA"), e.paths.appdata());
    assert_eq!(
        dir("LOCALAPPDATA").join("copilot"),
        e.paths.copilot_cache(),
        "LOCALAPPDATA"
    );
    assert_eq!(dir("CLAUDE_CONFIG_DIR"), e.paths.claude_dir());
    assert_eq!(dir("COPILOT_HOME"), e.paths.copilot_dir());
    assert_eq!(dir("COPILOT_CACHE_HOME"), e.paths.copilot_cache());
    assert_eq!(
        dir("XDG_CONFIG_HOME").join("opencode"),
        e.paths.opencode_dir()
    );
    assert_eq!(
        dir("XDG_DATA_HOME").join("opencode").join("auth.json"),
        e.paths.opencode_auth()
    );
    assert_eq!(dir("CODEX_HOME"), e.paths.codex_dir());
    assert_eq!(got["CARGO_MANIFEST_DIR"], serde_json::Value::Null);
    assert!(got["SystemRoot"].is_string());
    assert_eq!(
        got["PATH"].as_str(),
        e.paths.cli_search().path.to_str(),
        "PATH is the search path"
    );
    assert_eq!(got["COPILOT_AUTO_UPDATE"], "false");
}

/// With the real home, a CLI runs with acm's environment as it is (it has
/// to find its own sign-in); only its auto-update is turned off.
#[test]
fn with_the_real_home_the_environment_is_inherited() {
    let e = env();
    let real = Paths::resolve_with(None, || Some(e.fx.home.clone()))
        .unwrap()
        .with_cli_path(e.paths.cli_search().path);
    assert!(!real.isolated());
    let got = child_env(&e, &real, &["CARGO_MANIFEST_DIR", "COPILOT_AUTO_UPDATE"]);
    assert!(got["CARGO_MANIFEST_DIR"].is_string());
    assert_eq!(got["COPILOT_AUTO_UPDATE"], "false");
}

/// A process the command leaves behind is ended with it (job object).
#[test]
fn what_a_command_leaves_behind_is_ended() {
    let e = env();
    let out = cli::run(
        "claude",
        &["orphan".into()],
        &e.paths.cli_search(),
        &e.paths.cli_env(),
        RunLimits::default(),
    )
    .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    let beat = e.stub.join("node_modules/stub/heartbeat.txt");
    std::thread::sleep(Duration::from_millis(500));
    let first = fs::read_to_string(&beat).unwrap_or_default();
    assert!(!first.is_empty(), "the process left behind never started");
    std::thread::sleep(Duration::from_millis(800));
    let later = fs::read_to_string(&beat).unwrap_or_default();
    assert_eq!(first, later, "the process left behind still runs");
}

/// `CLAUDE_CONFIG_DIR` / `COPILOT_HOME` set for the real home: the CLI
/// would write elsewhere than acm reads, so the switch is refused.
#[test]
fn a_moved_cli_folder_is_not_switched() {
    let e = env();
    let paths = e.paths.clone().with_cli_moved("CLAUDE_CONFIG_DIR");
    let r = scan::scan(&paths);
    let demo = find(&r, "demo");
    assert!(!demo.readers[0].switchable);
    let reason = demo.readers[0].reason.as_ref().unwrap().ja();
    assert!(reason.contains("CLAUDE_CONFIG_DIR"), "{reason}");
    assert_eq!(
        plan(&paths, "demo", false).unwrap_err().code(),
        "not_switchable"
    );
    // The other CLI is not affected.
    assert!(find(&r, "cplug").readers[0].switchable);
    let paths = e.paths.clone().with_cli_moved("COPILOT_HOME");
    let r = scan::scan(&paths);
    let reason = find(&r, "cplug").readers[0].reason.clone().unwrap();
    let reason = reason.ja();
    assert!(reason.contains("COPILOT_HOME"), "{reason}");
    assert!(find(&r, "demo").readers[0].switchable);
}

/// Whether the stand-in was started at all (`calls.log`).
fn calls(e: &Env) -> String {
    fs::read_to_string(e.stub.join("node_modules/stub/calls.log")).unwrap_or_default()
}

// ---- plans and applying ------------------------------------------------------------

#[test]
fn plugin_keys_are_checked() {
    for ok in ["demo@market", "a.b-c_d@claude-plugins-official", "x1@y2"] {
        assert!(valid_plugin_key(ok), "{ok}");
    }
    for bad in [
        "demo", "@m", "d@", "-x@m", "x@-m", "a b@m", "a&b@m", "a@m@n", "a/b@m", "a\\b@m", "..@m",
        "a..b@m", "a@m;calc", "a\"@m", "%x%@m", "a@m\n",
    ] {
        assert!(!valid_plugin_key(bad), "{bad:?}");
    }
    // A plugin with such a name is listed, but not switched.
    let e = env();
    let r = scan::scan(&e.paths);
    for name in ["bad name", "-opt"] {
        let a = find(&r, name);
        assert!(!a.readers[0].switchable, "{name}");
        assert!(
            a.readers[0]
                .reason
                .as_ref()
                .unwrap()
                .ja()
                .contains("使えない文字")
        );
        let err = plan(&e.paths, name, false).unwrap_err();
        assert_eq!(err.code(), "not_switchable", "{name}: {err}");
    }
}

/// No CLI on the path: the plugin is listed as not switchable.
#[test]
fn a_missing_cli_is_reported() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let demo = find(&r, "demo");
    assert!(!demo.readers[0].switchable);
    assert!(
        demo.readers[0]
            .reason
            .as_ref()
            .unwrap()
            .ja()
            .contains("CLI(claude)が見つかりません")
    );
    let cplug = find(&r, "cplug");
    assert!(
        cplug.readers[0]
            .reason
            .as_ref()
            .unwrap()
            .ja()
            .contains("CLI(copilot)が見つかりません")
    );
    // Copilot plugins installed without a marketplace stay read-only.
    let e = env();
    let r = scan::scan(&e.paths);
    let dplug = find(&r, "dplug");
    assert!(
        dplug.readers[0]
            .reason
            .as_ref()
            .unwrap()
            .ja()
            .contains("config.json")
    );
}

/// The plan shows the command and the expected change; applying runs it,
/// checks the result and keeps the backup.
#[test]
fn claude_plugin_off_and_on_through_the_cli() {
    let e = env();
    let settings = e.paths.claude_settings();
    let original = fs::read(&settings).unwrap();
    let p = plan(&e.paths, "demo", false).unwrap();
    assert_eq!(p.commands.len(), 1);
    assert_eq!(p.commands[0].program, "claude");
    assert_eq!(
        p.commands[0].args,
        [
            "plugin",
            "disable",
            "demo@market",
            "--scope",
            "user",
            "--json"
        ]
    );
    let view = serde_json::to_value(display::view(&e.paths, &p)).unwrap();
    assert_eq!(view["commands"][0]["args"][2], "demo@market");
    assert_eq!(view["files"][0]["predicted"], true);
    assert_eq!(
        view["files"][0]["lines"][0]["key"],
        "enabledPlugins.\"demo@market\""
    );
    assert_eq!(
        fs::read(&settings).unwrap(),
        original,
        "planning writes nothing"
    );

    engine::apply(&e.paths, &p, &quick()).unwrap();
    let r = scan::scan(&e.paths);
    assert_eq!(find(&r, "demo").readers[0].enabled, Some(false));
    let m = engine::read_backup(&e.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "applied");
    let blob = e.paths.backups_dir().join(&p.backup_id).join("0.bin");
    assert_eq!(fs::read(blob).unwrap(), original);

    let p = plan(&e.paths, "demo", true).unwrap();
    assert_eq!(p.commands[0].args[1], "enable");
    engine::apply(&e.paths, &p, &quick()).unwrap();
    let r = scan::scan(&e.paths);
    assert_eq!(find(&r, "demo").readers[0].enabled, Some(true));
}

#[test]
fn copilot_plugin_through_the_cli() {
    let e = env();
    let p = plan(&e.paths, "cplug", true).unwrap();
    assert_eq!(p.commands[0].program, "copilot");
    assert_eq!(p.commands[0].args, ["plugin", "enable", "cplug@cmarket"]);
    engine::apply(&e.paths, &p, &quick()).unwrap();
    let r = scan::scan(&e.paths);
    assert_eq!(find(&r, "cplug").readers[0].enabled, Some(true));
}

/// The CLI ends without reaching the state: a failure with its output and
/// the backup's place; acm puts nothing back.
#[test]
fn a_run_that_does_not_reach_the_state_fails() {
    let e = env();
    let settings = e.paths.claude_settings();
    for (name, code, says) in [
        ("noop", "cli_failed", "already in that state"),
        ("fail", "cli_failed", "could not change"),
        ("extra", "cli_unexpected", "ok"),
    ] {
        let before = fs::read(&settings).unwrap();
        let p = plan(&e.paths, name, false).unwrap();
        let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
        assert_eq!(err.code(), code, "{name}: {err}");
        let text = err.to_string();
        assert!(text.contains(says), "{name}: {text}");
        assert!(
            text.contains(&format!("~/.acm/backups/{}", p.backup_id)),
            "{text}"
        );
        assert!(!text.contains(&*e.fx.home.to_string_lossy()), "{text}");
        let m = engine::read_backup(&e.paths, &p.backup_id).unwrap();
        assert_eq!(m.status, "failed");
        if name != "extra" {
            assert_eq!(
                fs::read(&settings).unwrap(),
                before,
                "{name}: nothing written"
            );
        } else {
            // Not put back by acm: what the CLI wrote stays (see the docs).
            assert!(
                fs::read_to_string(&settings)
                    .unwrap()
                    .contains("changed-by-the-cli")
            );
        }
    }
}

/// The time limit applies to plugin switches too.
#[test]
fn a_plugin_switch_that_hangs_is_stopped() {
    let e = env();
    let p = plan(&e.paths, "hang", false).unwrap();
    let hooks = Hooks {
        cli_timeout: Some(Duration::from_secs(2)),
        ..Hooks::default()
    };
    let err = engine::apply(&e.paths, &p, &hooks).unwrap_err();
    assert_eq!(err.code(), "cli_timeout", "{err}");
    assert!(matches!(err, WriteError::Cli { .. }));
}

/// The plan shows what the command resolved to (`~` form): the file that
/// runs, and the program that runs it.
#[test]
fn the_plan_shows_the_file_that_runs() {
    let e = env();
    let p = plan(&e.paths, "demo", false).unwrap();
    let shown = &p.commands[0].resolved;
    assert_eq!(shown, "~/stub-bin/node_modules/stub/claude.js");
    let runner = p.commands[0].runner.as_deref().unwrap();
    assert!(runner.ends_with("node.exe"), "{runner}");
    for s in [shown.as_str(), runner] {
        assert!(!s.contains(&*e.fx.home.to_string_lossy()), "{s}");
    }
    let view = serde_json::to_value(display::view(&e.paths, &p)).unwrap();
    assert_eq!(view["commands"][0]["resolved"], shown.as_str());
    assert_eq!(view["commands"][0]["runner"], runner);
}

/// The approval covers the commands: what runs, what it resolved to, and
/// its arguments.
#[test]
fn the_digest_covers_the_commands() {
    let e = env();
    let p = plan(&e.paths, "demo", false).unwrap();
    let d = |cmds: &[engine::CliCommand]| engine::plan_digest(&p.id, &p.changes, cmds);
    assert_eq!(d(&p.commands), p.digest);
    assert_ne!(d(&[]), p.digest);
    let mut other = p.commands.clone();
    other[0].args[1] = "enable".into();
    assert_ne!(d(&other), p.digest);
    let mut other = p.commands.clone();
    other[0].program = "copilot".into();
    assert_ne!(d(&other), p.digest);
    let mut other = p.commands.clone();
    other[0].launch[0] = "C:\\elsewhere\\node.exe".into();
    assert_ne!(d(&other), p.digest);
}

/// Changed after the plan: the settings file, or what the command name
/// resolves to. Nothing is started.
#[test]
fn a_stale_plan_starts_nothing() {
    let e = env();
    let settings = e.paths.claude_settings();
    let p = plan(&e.paths, "demo", false).unwrap();
    let changed = fs::read_to_string(&settings)
        .unwrap()
        .replacen('{', "{\"model\":\"opus\",", 1);
    fs::write(&settings, &changed).unwrap();
    let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
    assert_eq!(err.code(), "stale", "{err}");
    assert_eq!(calls(&e), "", "the CLI was started");
    assert_eq!(fs::read_to_string(&settings).unwrap(), changed);

    // Another `claude` comes first on the path now.
    let p = plan(&e.paths, "demo", false).unwrap();
    let pkg = e.stub.join("node_modules/stub");
    fs::copy(pkg.join("claude.js"), pkg.join("other.js")).unwrap();
    let shim = fs::read_to_string(e.stub.join("claude.cmd")).unwrap();
    fs::write(
        e.stub.join("claude.cmd"),
        shim.replace("stub\\claude.js", "stub\\other.js"),
    )
    .unwrap();
    let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
    assert_eq!(err.code(), "stale", "{err}");
    assert!(err.to_string().contains("起動先"), "{err}");
    assert_eq!(calls(&e), "", "the CLI was started");
    assert!(
        !e.paths.backups_dir().join(&p.backup_id).exists(),
        "no backup for a plan that was not applied"
    );
}

/// A plan that runs a command never also edits files: `apply` would not
/// write them.
#[test]
fn a_plan_mixing_a_command_and_file_edits_is_refused() {
    let e = env();
    let mut p = plan(&e.paths, "demo", false).unwrap();
    let other = e.paths.copilot_settings();
    let before = fs::read(&other).ok();
    let mut extra = p.changes[0].clone();
    extra.path = other.clone();
    extra.before = match &before {
        Some(b) => engine::Snap::File(b.clone()),
        None => engine::Snap::Absent,
    };
    p.changes.push(extra.clone());
    assert_eq!(
        engine::check_mixed(&p.changes, &p.commands)
            .unwrap_err()
            .code(),
        "unsupported"
    );
    let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    assert!(err.to_string().contains("混ざっている"), "{err}");
    assert_eq!(calls(&e), "", "the CLI was started");
    assert_eq!(fs::read(&other).ok(), before);
    // A moved item (not a settings file) is refused too.
    let mut p = plan(&e.paths, "demo", false).unwrap();
    let mut stash = p.changes[0].clone();
    stash.role = engine::Role::Stash;
    p.changes = vec![stash];
    assert!(engine::check_mixed(&p.changes, &p.commands).is_err());
    // Without commands, any change is fine.
    assert!(engine::check_mixed(&[extra], &[]).is_ok());
}

/// The CLI's output in the error: the home as `~`, and a user name in any
/// other path hidden.
#[test]
fn the_output_summary_hides_user_names() {
    let e = env();
    let p = plan(&e.paths, "fail", false).unwrap();
    let err = engine::apply(&e.paths, &p, &quick())
        .unwrap_err()
        .to_string();
    assert!(err.contains(r"C:\Users\<user>\AppData\log.txt"), "{err}");
    assert!(!err.contains("someone"), "{err}");
}

/// Restoring the backup of a CLI switch writes the file directly: the plan
/// says so.
#[test]
fn restoring_a_cli_switch_carries_a_note() {
    let e = env();
    let p = plan(&e.paths, "demo", false).unwrap();
    engine::apply(&e.paths, &p, &quick()).unwrap();
    let m = engine::read_backup(&e.paths, &p.backup_id).unwrap();
    assert_eq!(m.commands, ["claude"]);
    let r = engine::plan_restore(&e.paths, &p.backup_id).unwrap();
    assert!(r.commands.is_empty(), "a restore runs no CLI");
    assert!(
        r.notes
            .iter()
            .any(|n| n.ja().contains("設定ファイルを直接書き戻します")
                && n.ja().contains("食い違う")),
        "{:?}",
        r.notes
    );
    // A backup of a plain file edit has no such note.
    let s = toggle::plan_toggle(
        &e.paths,
        &scan::scan(&e.paths),
        &Request {
            asset_id: scan::scan(&e.paths)
                .assets
                .iter()
                .find(|a| a.kind == Kind::Skill && a.name == "linked-skill")
                .unwrap()
                .id
                .clone(),
            enabled: false,
            harnesses: None,
        },
    )
    .unwrap();
    engine::apply(&e.paths, &s, &quick()).unwrap();
    let r = engine::plan_restore(&e.paths, &s.backup_id).unwrap();
    assert!(r.notes.is_empty(), "{:?}", r.notes);
}
