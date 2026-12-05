//! The foundation of the marketplaces (stage M, unit MF) in the write
//! engine, in a fake home: a marketplace's command is dispatched to its
//! own checks ([`acm_core::market::manage`]), runs in `~/.acm/run` with
//! its own environment, writes nothing itself (`check_mixed`), keeps
//! copies of what it rewrites, binds its approval to what it must leave,
//! and leaves a backup that older versions of acm still list and that acm
//! does not restore (`not_restorable`). Also the wire shapes the other
//! units build on: the plan request, the outcome, the codes, and the
//! environment the CLIs get. Nothing here touches the real profile or
//! starts a real CLI: the stand-ins of `cli_stub` only.

mod cli_stub;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use acm_core::market::manage::{
    self, Dependent, MarketAction, MarketExpect, MarketPlanRequest, MarketRole,
};
use acm_core::model::{CliState, HarnessId, MarketCode, Scope, UpdateCode};
use acm_core::paths::Paths;
use acm_core::text::Describe;
use acm_core::update::{OutcomeKind, UpdateOutcome};
use acm_core::write::engine::{
    self, Change, CliCommand, Expect, Format, Hooks, Outcome, Plan, PlanKind, Role, Snap,
    WriteError,
};
use acm_core::write::subject::{MarketSubject, Subject};
use serde::Deserialize;

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    /// The folder of the stand-in CLIs.
    stub: PathBuf,
}

/// A fake home whose CLIs are the stand-ins (`claude`, `copilot`, `codex`).
fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let stub = root.join("stub-bin");
    let path = cli_stub::install(&stub);
    Home {
        paths: Paths::from_home(&root).with_cli_path(path),
        root,
        stub,
        _tmp: tmp,
    }
}

impl Home {
    fn log(&self, name: &str) -> PathBuf {
        self.stub.join("node_modules").join("stub").join(name)
    }

    fn started(&self) -> bool {
        self.log("calls.log").exists()
    }
}

fn expect(harness: HarnessId, action: MarketAction, watched: Vec<PathBuf>) -> MarketExpect {
    MarketExpect {
        harness,
        action,
        role: MarketRole::Run,
        name: Some("tools".into()),
        source: None,
        force: false,
        fingerprint: "f".repeat(64),
        dependents: Vec::new(),
        gone: Vec::new(),
        watched,
        cleanup: Vec::new(),
        listed: Vec::new(),
    }
}

/// A command of the stand-in `program` with `args`, started in
/// `~/.acm/run` with its own time limit, checked against `m`.
fn command(h: &Home, program: &str, args: &[&str], m: MarketExpect) -> CliCommand {
    let spec = acm_core::cli::resolve_in(program, &h.paths.cli_search()).unwrap();
    let (resolved, runner) = CliCommand::launch_shown(&h.paths, &spec);
    CliCommand {
        harness: Some(m.harness),
        program: program.into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: String::new(),
        expect: Expect::Market(Box::new(m)),
        cwd: Some(h.paths.run_dir()),
        cwd_shown: Some("~/.acm/run".into()),
        timeout: Some(Duration::from_secs(90)),
    }
}

fn subject(harness: HarnessId, action: MarketAction) -> MarketSubject {
    MarketSubject {
        harness,
        action,
        name: Some("tools".into()),
        source_kind: None,
        source_shown: String::new(),
        readd: None,
        force: false,
        removed: Vec::new(),
    }
}

/// A plan of one marketplace's command, keeping copies of `kept`.
fn plan(cmd: CliCommand, kept: Vec<PathBuf>) -> Plan {
    let Expect::Market(m) = &cmd.expect else {
        panic!("not a marketplace's command");
    };
    let s = subject(m.harness, m.action);
    Plan::new(
        PlanKind::Market,
        s.title(),
        None,
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Market(s))
    .with_commands(vec![cmd])
    .with_kept(kept)
}

fn manifest_value(paths: &Paths, id: &str) -> serde_json::Value {
    let text = fs::read(paths.backups_dir().join(id).join("manifest.json")).unwrap();
    serde_json::from_slice(&text).unwrap()
}

fn only_backup(paths: &Paths) -> engine::Manifest {
    let list = engine::list_backups(paths);
    assert_eq!(list.len(), 1, "{list:?}");
    list.into_iter().next().unwrap()
}

/// The variables a stand-in saw (`<cli> env NAME...`).
fn seen(h: &Home) -> serde_json::Value {
    serde_json::from_slice(&fs::read(h.log("env.json")).unwrap()).unwrap()
}

/// The folder the last stand-in started in.
fn last_cwd(h: &Home) -> PathBuf {
    let text = fs::read_to_string(h.log("runs.log")).unwrap();
    let last: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    PathBuf::from(last["cwd"].as_str().unwrap())
}

fn same_folder(a: &Path, b: &Path) -> bool {
    fs::canonicalize(a).unwrap() == fs::canonicalize(b).unwrap()
}

const VARS: &[&str] = &[
    "DISABLE_TELEMETRY",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "GIT_TERMINAL_PROMPT",
    "GCM_INTERACTIVE",
    "SSH_ASKPASS_REQUIRE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_CONFIG_NOSYSTEM",
    "COPILOT_AUTO_UPDATE",
    "DISABLE_AUTOUPDATER",
    "CLAUDE_CONFIG_DIR",
    "COPILOT_HOME",
];

fn env_args() -> Vec<&'static str> {
    std::iter::once("env").chain(VARS.iter().copied()).collect()
}

// ---- the engine ---------------------------------------------------------------------

/// A marketplace's command goes to the checks of `market::manage`: it
/// starts in `~/.acm/run` with the marketplaces' environment, the files it
/// rewrites are copied first, and a run that changed nothing is not taken
/// for a success. The backup is recorded as a switch with the
/// marketplace's subject and no entries; acm does not restore it.
#[test]
fn a_marketplace_command_runs_in_its_folder_with_its_environment() {
    let h = home();
    let settings = h.paths.claude_settings();
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, b"{\"enabledPlugins\":{}}").unwrap();
    let known = h.paths.claude_known_marketplaces();
    fs::create_dir_all(known.parent().unwrap()).unwrap();
    // The stand-in says `ok` and changes nothing for a `noop` name.
    let record = serde_json::to_vec(&serde_json::json!({
        "noop-tools": {"source": {"source": "github", "repo": "o/tools"}},
    }))
    .unwrap();
    fs::write(&known, &record).unwrap();
    let id = acm_core::market::catalogs::read(
        &h.paths,
        &acm_core::safefs::SafeFs::new(&h.paths),
        HarnessId::Claude,
    )
    .into_rows()
    .into_iter()
    .find(|r| r.name == "noop-tools")
    .unwrap()
    .id;
    let p = manage::plan(
        &h.paths,
        &acm_core::scan::scan(&h.paths),
        &MarketPlanRequest::Remove {
            harness: HarnessId::Claude,
            marketplace_id: id,
        },
        None,
    )
    .unwrap();
    assert_eq!(p.kind, PlanKind::Market);
    assert!(p.changes.is_empty());

    let err = engine::apply(&h.paths, &p, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "cli_failed", "{err}");
    assert!(err.problem().message().en().contains("noop-tools"), "{err}");
    // Started once, in `~/.acm/run`, with what every marketplace's command
    // and every `claude` get.
    assert!(h.started());
    assert!(same_folder(&last_cwd(&h), &h.paths.run_dir()));
    let run = fs::read_to_string(h.log("runs.log")).unwrap();
    let run: serde_json::Value = serde_json::from_str(run.lines().last().unwrap()).unwrap();
    let v = &run["env"];
    for (k, want) in [
        ("DISABLE_TELEMETRY", "1"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GCM_INTERACTIVE", "never"),
        ("SSH_ASKPASS_REQUIRE", "never"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("COPILOT_AUTO_UPDATE", "false"),
        ("DISABLE_AUTOUPDATER", "1"),
    ] {
        assert_eq!(v[k], want, "{k}: {v}");
    }
    assert_eq!(
        v["GIT_CEILING_DIRECTORIES"].as_str().map(PathBuf::from),
        Some(h.paths.state_dir())
    );
    // (`CLAUDE_CONFIG_DIR` is not in `runs.log`: the removals of
    // `market_manage_claude.rs` rewrite the fake home through it.)
    // The files acm read stay as they were (nothing is put back either).
    assert_eq!(fs::read(&settings).unwrap(), b"{\"enabledPlugins\":{}}");
    assert_eq!(fs::read(&known).unwrap(), record);

    // The backup: `toggle` on disk, the subject `market`, no entries, the
    // kept copies, failed.
    let m = only_backup(&h.paths);
    assert_eq!(m.status, "failed");
    assert_eq!(m.kind, PlanKind::Toggle);
    assert_eq!(engine::backup_kind(&m), PlanKind::Market);
    assert!(m.entries.is_empty());
    assert_eq!(m.commands, ["claude"]);
    assert_eq!(m.kept.len(), 3);
    assert_eq!(m.kept[0].path, settings);
    assert_eq!(m.kept[0].blob.as_deref(), Some("k0.bin"));
    let dir = h.paths.backups_dir().join(&m.id);
    assert_eq!(
        fs::read(dir.join("k0.bin")).unwrap(),
        b"{\"enabledPlugins\":{}}"
    );
    assert_eq!(fs::read(dir.join("k1.bin")).unwrap(), record);
    assert_eq!(m.kept[2].blob, None);
    assert_eq!(m.kept[2].digest, Snap::Absent.digest());
    let v = manifest_value(&h.paths, &m.id);
    assert_eq!(v["kind"], "toggle", "{v}");
    assert_eq!(v["subject"]["type"], "market");
    assert_eq!(v["subject"]["action"], "remove");
    assert_eq!(
        v["title"],
        "Claude Code から marketplace「noop-tools」を削除する"
    );
    assert_eq!(
        engine::backup_title(&m).en(),
        "Remove the marketplace “noop-tools” from Claude Code"
    );

    // acm does not restore it: the code of P5, its own reason.
    let why = acm_core::update::restore::restorable(&m).unwrap_err();
    assert!(why.en().contains("cannot restore a marketplace"), "{why:?}");
    let err = engine::plan_restore(&h.paths, &m.id).unwrap_err();
    assert_eq!(err.code(), UpdateCode::NotRestorable.as_str());
    assert!(matches!(err, WriteError::Refused { .. }), "{err:?}");
    assert_eq!(err.problem().lines[0].en(), why.as_sentence().en());
}

/// Copilot's command gets the marketplaces' environment without what only
/// `claude` gets.
#[test]
fn copilot_gets_the_environment_without_claudes_variables() {
    let h = home();
    let m = expect(HarnessId::Copilot, MarketAction::List, Vec::new());
    let p = plan(command(&h, "copilot", &env_args(), m), Vec::new());
    let err = engine::apply(&h.paths, &p, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    let v = seen(&h);
    assert_eq!(v["DISABLE_TELEMETRY"], serde_json::Value::Null, "{v}");
    assert_eq!(
        v["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"],
        serde_json::Value::Null
    );
    assert_eq!(v["GIT_TERMINAL_PROMPT"], "0");
    assert_eq!(v["GCM_INTERACTIVE"], "never");
    assert_eq!(
        v["COPILOT_HOME"].as_str().map(PathBuf::from),
        Some(h.paths.copilot_dir())
    );
    let m = only_backup(&h.paths);
    assert_eq!(
        engine::backup_title(&m).en(),
        "Ask Copilot for its list of marketplaces"
    );
    let why = acm_core::update::restore::restorable(&m).unwrap_err();
    assert!(why.en().contains("list of marketplaces"), "{why:?}");
}

/// Nothing is started, and no backup made, when the command is not one acm
/// makes for a marketplace, its folder is not acm's empty one, or a file
/// it watches is one acm never opens.
#[test]
fn nothing_starts_when_the_command_is_not_one_acm_makes() {
    let h = home();
    let refused = |p: &Plan, code: &str| {
        let err = engine::apply(&h.paths, p, &Hooks::default()).unwrap_err();
        assert_eq!(err.code(), code, "{err}");
        assert!(!h.started(), "the CLI was started");
        assert!(engine::list_backups(&h.paths).is_empty());
    };
    // Another folder.
    let mut cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    cmd.cwd = Some(h.root.clone());
    refused(&plan(cmd, Vec::new()), "unsupported");
    // Another harness's CLI.
    let cmd = command(
        &h,
        "copilot",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    refused(&plan(cmd, Vec::new()), "unsupported");
    // A harness whose marketplaces acm does not manage.
    let mut cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Opencode, MarketAction::Add, Vec::new()),
    );
    cmd.harness = Some(HarnessId::Opencode);
    refused(&plan(cmd, Vec::new()), "unsupported");
    // A file acm never opens.
    let creds = h.paths.claude_credentials();
    let cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, vec![creds.clone()]),
    );
    refused(&plan(cmd, vec![creds]), "denied");
    // `~/.acm/run` is not empty.
    fs::create_dir_all(h.paths.run_dir()).unwrap();
    fs::write(h.paths.run_dir().join("left.txt"), b"x").unwrap();
    let cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    refused(&plan(cmd, Vec::new()), "unsupported");
    fs::remove_file(h.paths.run_dir().join("left.txt")).unwrap();
    // The CLI writes elsewhere than acm reads.
    let moved = h.paths.clone().with_cli_moved("CLAUDE_CONFIG_DIR");
    let cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    let err = engine::apply(&moved, &plan(cmd, Vec::new()), &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "cli_unsupported", "{err}");
    assert!(err.problem().message().en().contains("CLAUDE_CONFIG_DIR"));
    assert!(!h.started());
}

/// A marketplace's commands come alone: no file change, no switch or
/// update beside them.
#[test]
fn a_marketplace_command_is_not_mixed() {
    let h = home();
    let cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    assert!(engine::check_mixed(&[], std::slice::from_ref(&cmd)).is_ok());
    let edit = Change {
        path: h.paths.claude_settings(),
        before: Snap::Absent,
        after: Snap::File(b"{}".to_vec()),
        format: Format::Json,
        role: Role::Config,
        summary: None,
        warning: None,
    };
    let err =
        engine::check_mixed(std::slice::from_ref(&edit), std::slice::from_ref(&cmd)).unwrap_err();
    assert_eq!(err.code(), "unsupported");
    assert!(err.to_string().contains("ファイルの書き換え"), "{err}");
    for other in [
        Expect::Switch {
            file: h.paths.claude_settings(),
            key: vec!["enabledPlugins".into(), "demo@market".into()],
            enabled: true,
        },
        Expect::PluginUpdate {
            harness: HarnessId::Claude,
            key: "demo@market".into(),
            installed: h.paths.claude_installed_plugins(),
            settings: h.paths.claude_settings(),
            record: "r".into(),
            cleanup: Vec::new(),
        },
    ] {
        let beside = CliCommand {
            expect: other,
            ..cmd.clone()
        };
        let err = engine::check_mixed(&[], &[cmd.clone(), beside]).unwrap_err();
        assert!(err.to_string().contains("種類の違うコマンド"), "{err}");
    }
    // Two of them (a check and the run) are one plan.
    let mut check = cmd.clone();
    if let Expect::Market(m) = &mut check.expect {
        m.role = MarketRole::Check;
    }
    assert!(engine::check_mixed(&[], &[check, cmd]).is_ok());
}

/// The approval is bound to everything a marketplace's command must leave,
/// its folder and its own time limit.
#[test]
fn the_digest_covers_what_a_marketplace_command_is_bound_to() {
    let h = home();
    let base_expect = expect(
        HarnessId::Copilot,
        MarketAction::Remove,
        vec![h.paths.copilot_settings()],
    );
    let base = command(&h, "copilot", &["env"], base_expect.clone());
    let digest =
        |c: &CliCommand| engine::plan_digest_with("id", &[], std::slice::from_ref(c), &[], &[]);
    let one = digest(&base);
    assert_eq!(one, digest(&base.clone()));
    let with = |f: &dyn Fn(&mut MarketExpect)| {
        let mut m = base_expect.clone();
        f(&mut m);
        CliCommand {
            expect: Expect::Market(Box::new(m)),
            ..base.clone()
        }
    };
    let dependent = Dependent {
        key: "p@tools".into(),
        scope: Some(Scope::User),
        project: None,
        enabled: Some(true),
        installed: true,
    };
    let changed: Vec<(&str, CliCommand)> = vec![
        ("harness", with(&|m| m.harness = HarnessId::Claude)),
        ("action", with(&|m| m.action = MarketAction::Add)),
        ("role", with(&|m| m.role = MarketRole::Check)),
        ("name", with(&|m| m.name = Some("other".into()))),
        ("no name", with(&|m| m.name = None)),
        ("force", with(&|m| m.force = true)),
        ("fingerprint", with(&|m| m.fingerprint = "0".repeat(64))),
        (
            "dependents",
            with(&|m| m.dependents = vec![dependent.clone()]),
        ),
        (
            "a dependent's switch",
            with(&|m| {
                m.dependents = vec![Dependent {
                    enabled: Some(false),
                    ..dependent.clone()
                }]
            }),
        ),
        (
            "gone",
            with(&|m| m.gone = vec![h.paths.copilot_marketplaces().join("x")]),
        ),
        ("watched", with(&|m| m.watched = Vec::new())),
        ("cleanup", with(&|m| m.cleanup = vec!["d@dir".into()])),
        ("listed", with(&|m| m.listed = vec!["tools".into()])),
        (
            "cwd",
            CliCommand {
                cwd: Some(h.root.clone()),
                ..base.clone()
            },
        ),
        (
            "timeout",
            CliCommand {
                timeout: Some(Duration::from_secs(45)),
                ..base.clone()
            },
        ),
    ];
    for (what, c) in changed {
        assert_ne!(digest(&c), one, "{what}");
    }
}

/// The limits and the environment of a marketplace's command: its own
/// time limit, the end of its output kept (the CLIs answer last), and the
/// marketplaces' environment in its folder.
#[test]
fn limits_and_environment_of_a_marketplace_command() {
    use acm_core::update::{env_for, limits_for};
    let h = home();
    let cmd = command(
        &h,
        "claude",
        &["env"],
        expect(HarnessId::Claude, MarketAction::Add, Vec::new()),
    );
    let l = limits_for(&cmd, Some(Duration::from_secs(2)));
    assert_eq!(l.timeout, Duration::from_secs(90));
    assert!(l.keep_tail);
    let env = env_for(&h.paths, &cmd);
    assert_eq!(env.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    let mut want = h.paths.market_cli_env("claude");
    want.cwd = Some(h.paths.run_dir());
    assert_eq!(env, want);
    // `claude`'s variables are given once.
    let n = env
        .vars
        .iter()
        .filter(|(k, _)| k == "DISABLE_TELEMETRY")
        .count();
    assert_eq!(n, 1);
}

// ---- the environment ------------------------------------------------------------------

fn var(env: &acm_core::cli::ChildEnv, k: &str) -> Option<String> {
    env.vars
        .iter()
        .rev()
        .find(|(n, _)| n == k)
        .map(|(_, v)| v.to_string_lossy().into_owned())
}

/// For the real home, a marketplace's CLI gets acm's environment less what
/// git must never get (as `git_env` removes it), with git kept from
/// prompting and from looking above `~/.acm`; the person's own git
/// settings stay. Nothing is started here.
#[test]
fn the_marketplace_environment_of_the_real_home() {
    let tmp = tempfile::tempdir().unwrap();
    let real = Paths::resolve_with(None, || Some(tmp.path().to_path_buf())).unwrap();
    assert!(!real.isolated());
    let env = real.market_cli_env("claude");
    assert!(!env.clear);
    assert!(env.path_exclude.is_empty());
    for k in [
        "GIT_CURL_VERBOSE",
        "GIT_ASKPASS",
        "SSH_ASKPASS",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_3",
        "GIT_TRACE",
        "GIT_TRACE2_EVENT",
        "GIT_ALLOW_PROTOCOL",
        "GIT_SSL_NO_VERIFY",
        "GIT_DIR",
        "git_curl_verbose",
    ] {
        assert!(env.removes(OsStr::new(k)), "{k}");
    }
    for k in [
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_SSH",
        "GIT_SSH_COMMAND",
        "PATH",
        "HOME",
        "USERPROFILE",
    ] {
        assert!(!env.removes(OsStr::new(k)), "{k}");
    }
    assert_eq!(var(&env, "GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
    assert_eq!(var(&env, "GCM_INTERACTIVE").as_deref(), Some("never"));
    assert_eq!(var(&env, "SSH_ASKPASS_REQUIRE").as_deref(), Some("never"));
    assert_eq!(
        var(&env, "GIT_CEILING_DIRECTORIES").map(PathBuf::from),
        Some(real.state_dir())
    );
    assert_eq!(var(&env, "DISABLE_TELEMETRY").as_deref(), Some("1"));
    assert_eq!(
        var(&env, "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC").as_deref(),
        Some("1")
    );
    // The real home is not pointed anywhere else.
    assert_eq!(var(&env, "HOME"), None);
    assert_eq!(var(&env, "GIT_CONFIG_NOSYSTEM"), None);
    // Copilot and Codex: the same, without `claude`'s variables.
    for program in ["copilot", "codex"] {
        let env = real.market_cli_env(program);
        assert_eq!(var(&env, "DISABLE_TELEMETRY"), None, "{program}");
        assert_eq!(var(&env, "GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
        assert!(env.removes(OsStr::new("GIT_CURL_VERBOSE")));
    }
    // The switches and updates of P5 keep their environment.
    assert!(real.cli_env().remove.is_empty());
}

/// For a fake home, every CLI acm starts reads no system git settings and
/// does not find `gh` (the system's key store is shared): a folder of the
/// search path that holds `gh` is left out of the CLI's `PATH`, unless it
/// also holds `node` or `git`.
#[test]
fn a_fake_home_keeps_gh_and_the_system_settings_away() {
    let h = home();
    let exe = |n: &str| {
        if cfg!(windows) {
            format!("{n}.exe")
        } else {
            n.to_string()
        }
    };
    let gh_only = h.root.join("gh-only");
    let gh_node = h.root.join("gh-node");
    for d in [&gh_only, &gh_node] {
        fs::create_dir_all(d).unwrap();
        fs::write(d.join(exe("gh")), b"").unwrap();
    }
    fs::write(gh_node.join(exe("node")), b"").unwrap();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&h.paths.cli_search().path).collect();
    dirs.extend([gh_only.clone(), gh_node.clone()]);
    let paths = h
        .paths
        .clone()
        .with_cli_path(std::env::join_paths(&dirs).unwrap());
    let env = paths.cli_env();
    assert!(env.clear);
    assert_eq!(env.path_exclude, vec![gh_only.clone()]);
    assert_eq!(var(&env, "GIT_CONFIG_NOSYSTEM").as_deref(), Some("1"));
    // The marketplaces' environment is built on it.
    assert_eq!(
        paths.market_cli_env("copilot").path_exclude,
        vec![gh_only.clone()]
    );
    // The PATH the CLI gets.
    let search = paths.cli_search();
    let path = env.filtered_path(&search.path);
    let kept: Vec<PathBuf> = std::env::split_paths(&path).collect();
    assert!(!kept.contains(&gh_only), "{kept:?}");
    assert!(kept.contains(&gh_node), "{kept:?}");
    let out = acm_core::cli::run(
        "claude",
        &["env".into(), "PATH".into()],
        &search,
        &env,
        acm_core::cli::RunLimits::default(),
    )
    .unwrap();
    assert_eq!(out.code, Some(0), "{out:?}");
    let child: Vec<PathBuf> = std::env::split_paths(seen(&h)["PATH"].as_str().unwrap()).collect();
    assert!(
        !child.iter().any(|d| d.file_name() == gh_only.file_name()),
        "{child:?}"
    );
    assert!(
        child.iter().any(|d| d.file_name() == gh_node.file_name()),
        "{child:?}"
    );
    // The real home: nothing is left out.
    let tmp = tempfile::tempdir().unwrap();
    let real = Paths::resolve_with(None, || Some(tmp.path().to_path_buf()))
        .unwrap()
        .with_cli_path(std::env::join_paths(&dirs).unwrap());
    assert!(real.cli_env().path_exclude.is_empty());
}

// ---- the paths and the scan ------------------------------------------------------------

#[test]
fn the_files_of_stage_m() {
    let p = Paths::from_home("h").with_codex_home("cx");
    let plugins = Path::new("h").join(".claude").join("plugins");
    assert_eq!(
        p.claude_plugin_directory_state(),
        plugins.join("plugin-directory-marketplace.json")
    );
    assert_eq!(
        p.claude_plugin_directory_cache(),
        plugins.join("plugin-directory-cache-v2.json")
    );
    assert_eq!(
        p.claude_known_marketplaces_claudeai(),
        plugins.join("known_marketplaces_claudeai.json")
    );
    assert_eq!(
        p.copilot_freshness(),
        Path::new("h")
            .join("AppData")
            .join("Local")
            .join("copilot")
            .join("marketplaces")
            .join("freshness.json")
    );
    assert_eq!(
        p.codex_installed_marketplaces(),
        Path::new("cx").join(".tmp").join("marketplaces")
    );
    assert_eq!(
        p.codex_curated(),
        Path::new("cx").join(".tmp").join("plugins")
    );
    assert_eq!(
        p.agents_personal_marketplace(),
        Path::new("h")
            .join(".agents")
            .join("plugins")
            .join("marketplace.json")
    );
}

/// Codex's CLI is found on `PATH` only, and is never "moved" (acm follows
/// `CODEX_HOME` itself).
#[test]
fn codex_is_found_on_the_path_only() {
    let h = home();
    // Without the stand-in `codex` on the `PATH`.
    fs::remove_file(h.stub.join("codex.cmd")).unwrap();
    let r = acm_core::scan::scan(&h.paths);
    assert_eq!(r.cli.codex, CliState::Missing);
    assert_eq!(r.cli.claude, CliState::Ready);
    let codex = h.root.join("codex-bin");
    let path = cli_stub::install_script(&codex, "codex", "process.exit(0);\n");
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&h.paths.cli_search().path).collect();
    dirs.extend(std::env::split_paths(&path));
    let paths = h
        .paths
        .clone()
        .with_cli_path(std::env::join_paths(dirs).unwrap());
    assert_eq!(acm_core::scan::scan(&paths).cli.codex, CliState::Ready);
    for var in ["CLAUDE_CONFIG_DIR", "COPILOT_HOME"] {
        assert_eq!(paths.clone().with_cli_moved(var).cli_moved("codex"), None);
    }
    // The scan only looks for it.
    assert!(!h.started());
}

// ---- the plans ---------------------------------------------------------------------------

/// The request: `add`, `remove` (by the row's id) and `list`, with
/// `action` as the tag.
#[test]
fn market_plan_requests_on_the_wire() {
    let read = |v: serde_json::Value| serde_json::from_value::<MarketPlanRequest>(v);
    let add = read(serde_json::json!({
        "harness": "claude", "action": "add", "source": "owner/repo", "gitRef": "main"
    }))
    .unwrap();
    assert_eq!(
        add,
        MarketPlanRequest::Add {
            harness: HarnessId::Claude,
            source: "owner/repo".into(),
            git_ref: Some("main".into()),
        }
    );
    assert_eq!(add.action(), MarketAction::Add);
    let add =
        read(serde_json::json!({"harness": "codex", "action": "add", "source": "x"})).unwrap();
    assert!(matches!(add, MarketPlanRequest::Add { git_ref: None, .. }));
    let remove = read(serde_json::json!({
        "harness": "copilot", "action": "remove", "marketplaceId": "0123456789abcdef"
    }))
    .unwrap();
    assert_eq!(remove.harness(), HarnessId::Copilot);
    assert_eq!(remove.action(), MarketAction::Remove);
    let list = read(serde_json::json!({"harness": "copilot", "action": "list"})).unwrap();
    assert_eq!(
        list,
        MarketPlanRequest::List {
            harness: HarnessId::Copilot
        }
    );
    for bad in [
        serde_json::json!({"harness": "copilot", "action": "update"}),
        serde_json::json!({"harness": "copilot"}),
        serde_json::json!({"action": "list"}),
        serde_json::json!({"harness": "copilot", "action": "remove", "name": "tools"}),
        serde_json::json!({"harness": "nobody", "action": "list"}),
    ] {
        assert!(read(bad.clone()).is_err(), "{bad}");
    }
}

/// Making a plan: only Copilot is asked for its list, only the three
/// harnesses are managed, and the skeletons make no plan yet (Claude Code's
/// plans are in `market_manage_claude.rs`). Nothing is started.
#[test]
fn plans_are_refused_until_their_unit_is_in() {
    let h = home();
    let scan = acm_core::scan::scan(&h.paths);
    let plan_of = |req: MarketPlanRequest| manage::plan(&h.paths, &scan, &req, None).unwrap_err();
    let e = plan_of(MarketPlanRequest::List {
        harness: HarnessId::Claude,
    });
    assert_eq!(e.code(), "unsupported");
    assert!(e.problem().message().en().contains("only Copilot"), "{e}");
    let e = plan_of(MarketPlanRequest::List {
        harness: HarnessId::Opencode,
    });
    assert!(e.problem().message().en().contains("only Copilot"), "{e}");
    let e = plan_of(MarketPlanRequest::Remove {
        harness: HarnessId::Strata,
        marketplace_id: "0123456789abcdef".into(),
    });
    assert!(e.problem().message().en().contains("Strata"), "{e}");
    for harness in [HarnessId::Copilot, HarnessId::Codex] {
        let e = plan_of(MarketPlanRequest::Add {
            harness,
            source: "owner/repo".into(),
            git_ref: None,
        });
        assert_eq!(e.code(), "unsupported", "{harness:?}");
        assert!(e.problem().message().en().contains("does not support"));
    }
    let e = plan_of(MarketPlanRequest::List {
        harness: HarnessId::Copilot,
    });
    assert!(e.problem().message().en().contains("does not support"));
    // A source the input check refuses answers with the code of a bad source.
    let fs = acm_core::safefs::SafeFs::new(&h.paths);
    let e = manage::source::parse(&h.paths, &fs, HarnessId::Claude, "file:///x", None).unwrap_err();
    assert_eq!(e.code, MarketCode::SourceInvalid);
    let w: WriteError = e.into();
    assert_eq!(w.code(), "market_source_invalid");
    assert!(!h.started());
}

// ---- the outcome and the codes ----------------------------------------------------------

/// An update's outcome keeps the shape of P5 on the wire; a marketplace's
/// adds its name, its row's id and how to add it again.
#[test]
fn the_outcome_keeps_the_shape_of_an_update() {
    let o: Outcome = UpdateOutcome {
        kind: OutcomeKind::UpToDate,
        from: None,
        to: Some("1.1.0".into()),
    }
    .into();
    assert_eq!(
        serde_json::to_value(&o).unwrap(),
        serde_json::json!({"kind": "upToDate", "to": "1.1.0"})
    );
    let o: Outcome = UpdateOutcome {
        kind: OutcomeKind::Updated,
        from: Some("1.0.0".into()),
        to: Some("1.1.0".into()),
    }
    .into();
    assert_eq!(
        serde_json::to_value(&o).unwrap(),
        serde_json::json!({"kind": "updated", "from": "1.0.0", "to": "1.1.0"})
    );
    let added = Outcome {
        kind: OutcomeKind::Added,
        from: None,
        to: None,
        name: Some("tools".into()),
        marketplace_id: Some(acm_core::market::catalogs::row_id(
            HarnessId::Claude,
            "Tools",
        )),
        readd: None,
    };
    let v = serde_json::to_value(&added).unwrap();
    assert_eq!(v["kind"], "added");
    assert_eq!(v["name"], "tools");
    assert_eq!(
        v["marketplaceId"],
        acm_core::market::catalogs::row_id(HarnessId::Claude, "tools")
    );
    assert!(v.get("readd").is_none() && v.get("from").is_none(), "{v}");
    for (k, s) in [
        (OutcomeKind::AlreadyAdded, "alreadyAdded"),
        (OutcomeKind::Removed, "removed"),
        (OutcomeKind::Listed, "listed"),
    ] {
        assert_eq!(serde_json::to_value(k).unwrap(), serde_json::json!(s));
    }
}

/// Every code of the marketplaces is in the screen's `WriteErrorCode`,
/// once, and reads back.
#[test]
fn every_market_code_is_known_to_the_screen() {
    let types = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/types.ts");
    let text = fs::read_to_string(types).unwrap();
    let start = text.find("export type WriteErrorCode").unwrap();
    let end = start + text[start..].find(';').unwrap();
    let union = &text[start..end];
    for c in MarketCode::ALL {
        let quoted = format!("'{}'", c.as_str());
        assert_eq!(union.matches(&quoted).count(), 1, "{}", c.as_str());
        assert_eq!(MarketCode::parse(c.as_str()), Some(c));
        assert_eq!(
            serde_json::to_value(c).unwrap(),
            serde_json::json!(c.as_str())
        );
        // Not a code of the updates (one place each).
        assert_eq!(UpdateCode::parse(c.as_str()), None);
    }
    let mut names: Vec<&str> = MarketCode::ALL.iter().map(|c| c.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), MarketCode::ALL.len());
}

// ---- older versions of acm ---------------------------------------------------------------

// `manifest.json` as the versions before P5 read it: their definitions,
// frozen here as in `update_engine.rs` (the current types would accept
// what they refuse).

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)]
enum OldPlanKind {
    Toggle,
    Restore,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)]
enum OldRole {
    Config,
    File,
    Stash,
    Ledger,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OldEntry {
    path: PathBuf,
    role: OldRole,
    before: String,
    blob: Option<String>,
    link_target: Option<PathBuf>,
    link_kind: Option<serde_json::Value>,
    before_digest: String,
    after_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OldToggleSubject {
    asset_name: String,
    harnesses: Vec<HarnessId>,
    enabled: bool,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[allow(dead_code)]
enum OldSubject {
    Toggle(OldToggleSubject),
    #[serde(rename_all = "camelCase")]
    Restore {
        #[serde(default)]
        of_id: Option<String>,
        #[serde(default)]
        base: Option<OldToggleSubject>,
        #[serde(default = "one")]
        depth: u32,
        #[serde(default)]
        legacy_title: Option<String>,
    },
}

/// The older versions' lenient reading of `subject`.
fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<OldSubject>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OldManifest {
    version: u32,
    id: String,
    created_at: String,
    kind: OldPlanKind,
    title: String,
    #[serde(default, deserialize_with = "lenient")]
    subject: Option<OldSubject>,
    asset_id: Option<String>,
    status: String,
    entries: Vec<OldEntry>,
    #[serde(default)]
    commands: Vec<String>,
}

/// A marketplace's backup stays in the list of older versions: the kind
/// is `toggle`, the subject they do not know is skipped (their title is
/// the Japanese one), and with no entries their rule finds nothing to
/// restore. The current acm refuses with `not_restorable`.
#[test]
fn older_versions_read_a_marketplace_backup() {
    let h = home();
    let kept = vec![h.paths.copilot_settings()];
    let m = expect(HarnessId::Copilot, MarketAction::Add, kept.clone());
    let p = plan(command(&h, "copilot", &["env"], m), kept);
    engine::apply(&h.paths, &p, &Hooks::default()).unwrap_err();
    let backup = only_backup(&h.paths);
    let text = fs::read(h.paths.backups_dir().join(&backup.id).join("manifest.json")).unwrap();
    let old: OldManifest = serde_json::from_slice(&text).unwrap();
    assert!(matches!(old.kind, OldPlanKind::Toggle));
    assert_eq!(
        old.subject, None,
        "a marketplace is not a subject they know"
    );
    assert_eq!(old.title, "Copilot に marketplace「tools」を追加する");
    assert!(
        old.entries.is_empty(),
        "the older rule finds nothing to restore"
    );
    assert_eq!(old.commands, ["copilot"]);
    // A manifest that says `market` would be dropped from their list.
    let mut v: serde_json::Value = serde_json::from_slice(&text).unwrap();
    v["kind"] = serde_json::json!("market");
    assert!(serde_json::from_value::<OldManifest>(v).is_err());
    // The current acm.
    let err = engine::plan_restore(&h.paths, &backup.id).unwrap_err();
    assert_eq!(err.code(), "not_restorable", "{err}");
    // A marketplace's subject read back as it was written.
    assert!(matches!(backup.subject, Some(Subject::Market(_))));
}
