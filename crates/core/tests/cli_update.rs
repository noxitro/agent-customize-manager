//! Plugin updates through the official CLIs (P5d, `update::plugins`), with
//! the stand-in commands of `tests/cli_stub` (`claude` and `copilot` behind
//! npm-style shims on a test `PATH`) in a fake home. Nothing here starts
//! the real CLIs: `tests/cli_real.rs` does, when chosen.
//!
//! The stand-in answers as the real CLIs did when measured (Claude Code
//! 2.1.310, Copilot 1.0.114); a plugin's name chooses the answer (see
//! `cli_stub/stub.js`).

mod cli_stub;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use acm_core::model::{AssetsResponse, Kind, UpdateMethod, UpdateState};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::update::{
    self, CheckCtx, GithubBase, OutcomeKind, PlanRequest, UndoScope, UpdateError,
};
use acm_core::write::display;
use acm_core::write::engine::{self, Applied, Hooks, Plan, PlanKind, WriteError};
use acm_core::write::toggle::{self, Request};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_json(path: &Path, v: &Value) {
    write(path, &serde_json::to_string_pretty(v).unwrap());
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// The Claude Code plugins of the fake home (`<name>@market`, 1.0.0): the
/// names choose the stand-in's answer.
const CLAUDE: [&str; 12] = [
    "demo", "uptodate", "skipped", "failed", "shown", "nojson", "liar", "extra", "enabled",
    "leaves", "flood", "hang",
];

/// The Copilot plugins (`<name>@cmarket`, 0.1.0).
const COPILOT: [&str; 7] = [
    "cplug", "uptodate", "failed", "broken", "purge", "enabled", "leaves",
];

struct Home {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
    /// The stand-ins' folder.
    stub: PathBuf,
}

impl Home {
    fn h(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    fn log(&self, name: &str) -> String {
        fs::read_to_string(self.stub.join("node_modules/stub").join(name)).unwrap_or_default()
    }

    /// The runs the stand-ins recorded: folder, arguments and the
    /// variables acm sets.
    fn runs(&self) -> Vec<Value> {
        self.log("runs.log")
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Every file of the fake home with its content.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        let mut stack = vec![self.home.clone()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap().filter_map(Result::ok) {
                let p = e.path();
                if p.starts_with(&self.stub) {
                    continue;
                }
                if p.is_dir() {
                    stack.push(p);
                } else {
                    let rel = p.strip_prefix(&self.home).unwrap().to_string_lossy();
                    out.insert(rel.replace('\\', "/"), fs::read(&p).unwrap());
                }
            }
        }
        out
    }
}

/// A fake home with Claude Code and Copilot plugins, a clone of Claude
/// Code's marketplace (`demo` is at 1.1.0 there, with hooks, an MCP server
/// and a `bin` folder), a directory marketplace of Copilot with a copy of
/// its plugin, and the stand-in CLIs on the CLI path.
fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let stub = home.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = Paths::from_home(&home).with_cli_path(path);
    let h = Home {
        _tmp: tmp,
        home,
        paths,
        stub,
    };

    // ---- Claude Code ----
    let mut installed = json!({"version": 2, "plugins": {}});
    let mut enabled = json!({});
    for name in CLAUDE {
        let key = format!("{name}@market");
        let dir = h.h(&format!(".claude/plugins/cache/market/{name}/1.0.0"));
        write_json(
            &dir.join(".claude-plugin/plugin.json"),
            &json!({"name": name, "version": "1.0.0", "description": format!("{name} plugin")}),
        );
        installed["plugins"][&key] = json!([{
            "scope": "user", "installPath": dir, "version": "1.0.0",
            "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z",
            "gitCommitSha": "0123456789abcdef0123456789abcdef01234567"
        }]);
        enabled[&key] = json!(true);
    }
    // A project's install of `demo` too (another scope of the same key).
    let proj = h.h(".claude/plugins/cache/market/demo/0.9.0");
    fs::create_dir_all(&proj).unwrap();
    installed["plugins"]["demo@market"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "scope": "project", "projectPath": h.h("proj"), "installPath": proj, "version": "0.9.0",
            "installedAt": "2026-01-01T00:00:00.000Z", "lastUpdated": "2026-01-01T00:00:00.000Z"
        }));
    write_json(&h.paths.claude_installed_plugins(), &installed);
    write_json(
        &h.paths.claude_settings(),
        &json!({"enabledPlugins": enabled}),
    );
    let copy = h.h(".claude/plugins/marketplaces/market");
    write_json(
        &copy.join(".claude-plugin/marketplace.json"),
        &json!({"name": "market", "plugins": [
            {"name": "demo", "source": "./plugins/demo"},
            {"name": "uptodate", "source": {"source": "npm", "package": "@o/uptodate"}}
        ]}),
    );
    let demo = copy.join("plugins/demo");
    write_json(
        &demo.join(".claude-plugin/plugin.json"),
        &json!({"name": "demo", "version": "1.1.0", "dependencies": ["left-pad"]}),
    );
    write_json(&demo.join("hooks/hooks.json"), &json!({"hooks": {}}));
    write_json(
        &demo.join(".mcp.json"),
        &json!({"mcpServers": {"demo-server": {"command": "node"}}}),
    );
    write(&demo.join("bin/demo-tool"), "#!/bin/sh\n");
    write_json(
        &h.paths.claude_known_marketplaces(),
        &json!({"market": {"source": {"source": "github", "repo": "owner/market"},
                           "installLocation": copy, "lastUpdated": "2026-11-20T10:00:00.000Z"}}),
    );

    // ---- Copilot ----
    let mut enabled = json!({"dplug@dirmkt": true});
    for name in COPILOT {
        write_json(
            &h.h(&format!(
                ".copilot/installed-plugins/cmarket/{name}/plugin.json"
            )),
            &json!({"name": name, "version": "0.1.0", "description": format!("{name} plugin")}),
        );
        enabled[format!("{name}@cmarket")] = json!(true);
    }
    // A copy of a directory marketplace's plugin (acm does not update it;
    // Copilot may clear it).
    write_json(
        &h.h(".copilot/installed-plugins/dirmkt/dplug/plugin.json"),
        &json!({"name": "dplug", "version": "0.1.0"}),
    );
    write_json(
        &h.paths.copilot_settings(),
        &json!({
            "enabledPlugins": enabled,
            "extraKnownMarketplaces": {
                "cmarket": {"source": {"source": "github", "repo": "owner/cmarket"}},
                "dirmkt": {"source": {"source": "directory", "path": h.h("dirmkt")}}
            }
        }),
    );
    h
}

fn find<'a>(r: &'a AssetsResponse, name: &str, harness: &str) -> &'a acm_core::model::Asset {
    r.assets
        .iter()
        .find(|a| {
            a.kind == Kind::Plugin
                && a.name == name
                && a.scope == acm_core::model::Scope::User
                && a.readers.iter().any(|x| x.harness.as_str() == harness)
        })
        .unwrap_or_else(|| panic!("plugin {name} of {harness}"))
}

/// The plan of the update of `name` (of `harness`), from a fresh scan.
fn plan(h: &Home, name: &str, harness: &str) -> Result<Plan, UpdateError> {
    plan_with(&h.paths, name, harness)
}

fn plan_with(paths: &Paths, name: &str, harness: &str) -> Result<Plan, UpdateError> {
    let r = scan::scan(paths);
    let a = find(&r, name, harness);
    let cancel = AtomicBool::new(false);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    update::plugins::plan(&ctx, &r, a)
}

/// As the server applies an update plan: the engine, then the record.
fn apply(h: &Home, p: &Plan) -> Result<Applied, WriteError> {
    let a = engine::apply(&h.paths, p, &Hooks::default())?;
    update::state::record_applied(&h.paths, p, &a);
    Ok(a)
}

fn version_of(h: &Home, key: &str) -> Value {
    read_json(&h.paths.claude_installed_plugins())["plugins"][key][0]["version"].clone()
}

// ---- plans ----------------------------------------------------------------------------

/// The plan runs `claude plugin update <key> --scope user --json` in
/// `~/.acm/run`, writes no file itself, keeps copies of the two files the
/// CLI rewrites, and says what the CLI is expected to change, what the new
/// version brings, where it connects, that it takes effect after a
/// restart and that acm cannot undo it.
#[test]
fn a_claude_code_plan_says_what_the_cli_does() {
    let h = home();
    let before = h.files();
    let p = plan(&h, "demo", "claude").unwrap();
    assert_eq!(h.files(), before, "planning writes nothing");
    assert_eq!(h.log("calls.log"), "", "planning starts no CLI");
    assert_eq!(p.kind, PlanKind::Update);
    assert!(p.changes.is_empty());
    assert_eq!(
        p.kept,
        [
            h.paths.claude_installed_plugins(),
            h.paths.claude_settings()
        ]
    );
    let c = &p.commands[0];
    assert_eq!(c.program, "claude");
    assert_eq!(
        c.args,
        [
            "plugin",
            "update",
            "demo@market",
            "--scope",
            "user",
            "--json"
        ]
    );
    assert!(!c.args.iter().any(|a| a == "-y" || a == "--accept-command"));
    assert_eq!(c.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert_eq!(c.cwd_shown.as_deref(), Some("~/.acm/run"));
    assert_eq!(c.timeout, Some(Duration::from_secs(300)));
    let u = p.update.as_ref().unwrap();
    assert_eq!(u.method, UpdateMethod::ClaudePlugin);
    assert_eq!((u.from.as_str(), u.to.as_str()), ("1.0.0", "1.1.0"));
    assert_eq!(u.undo, UndoScope::None);
    assert!(u.restart);
    let hosts: Vec<&str> = u.network.iter().map(|n| n.host.as_str()).collect();
    assert_eq!(hosts, ["github.com", "api.anthropic.com"]);
    // What the new version brings is the screen's to say (from `plugin`);
    // the cautions keep the other facts only.
    let b = &u.plugin.as_ref().unwrap().brings;
    assert!(b.known && b.hooks && b.bin);
    assert_eq!(b.mcp_servers, ["demo-server"]);
    assert_eq!(b.dependencies, ["left-pad"]);
    assert_eq!(u.cautions.len(), 1, "{:?}", u.cautions);
    assert!(u.cautions[0].en().contains("approval"));
    // The screen's part.
    let v = serde_json::to_value(display::view(&h.paths, &p)).unwrap();
    assert_eq!(v["kind"], "update");
    assert_eq!(v["commands"][0]["cwd"], "~/.acm/run");
    let pv = &v["update"]["plugin"];
    assert_eq!(pv["harness"], "claude");
    assert_eq!(pv["brings"]["known"], true);
    assert_eq!(pv["brings"]["mcpServers"], json!(["demo-server"]));
    assert_eq!(pv["brings"]["hooks"], true);
    assert_eq!(pv["brings"]["bin"], true);
    let predicted = pv["predicted"].to_string();
    assert!(
        predicted.contains("~/.claude/plugins/installed_plugins.json"),
        "{predicted}"
    );
    assert!(
        predicted.contains("~/.claude/plugins/cache/market/demo"),
        "{predicted}"
    );
    assert!(
        predicted.contains("~/.claude/plugins/marketplaces/market"),
        "{predicted}"
    );
    assert_eq!(v["update"]["undo"], "none");
    assert!(!v.to_string().contains(&*h.home.to_string_lossy()));
    // A plugin kept elsewhere (npm): acm cannot tell what comes in; its
    // registry is where the CLI connects.
    let p = plan(&h, "uptodate", "claude").unwrap();
    let u = p.update.as_ref().unwrap();
    assert!(!u.plugin.as_ref().unwrap().brings.known);
    assert!(u.network.iter().any(|n| n.host == "registry.npmjs.org"));
    assert_eq!(u.to, "", "the CLI decides the version");
}

/// The plan runs `copilot plugin update <key>` in `~/.acm/run`, keeps the
/// settings and the plugin's manifest, and names the copies of directory
/// marketplaces' plugins that Copilot may clear.
#[test]
fn a_copilot_plan_names_the_copies_it_may_clear() {
    let h = home();
    let p = plan(&h, "cplug", "copilot").unwrap();
    let c = &p.commands[0];
    assert_eq!(c.program, "copilot");
    assert_eq!(c.args, ["plugin", "update", "cplug@cmarket"]);
    assert_eq!(c.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    let manifest = h.h(".copilot/installed-plugins/cmarket/cplug/plugin.json");
    assert_eq!(p.kept, [h.paths.copilot_settings(), manifest]);
    let u = p.update.as_ref().unwrap();
    assert_eq!(u.method, UpdateMethod::CopilotPlugin);
    assert_eq!(u.from, "0.1.0");
    let cleanup = &u.plugin.as_ref().unwrap().cleanup;
    assert_eq!(cleanup, &["~/.copilot/installed-plugins/dirmkt/dplug"]);
    // The screen names them (from `plugin.cleanup`), not a caution too.
    assert!(
        !u.cautions.iter().any(|c| c.en().contains("dirmkt")),
        "{:?}",
        u.cautions
    );
    let hosts: Vec<&str> = u.network.iter().map(|n| n.host.as_str()).collect();
    assert_eq!(hosts, ["github.com"]);
    let predicted = serde_json::to_string(&u.plugin.as_ref().unwrap().predicted).unwrap();
    assert!(predicted.contains("~/.copilot/config.json"), "{predicted}");
}

/// What acm does not update, with the reason the detail shows too.
#[test]
fn what_acm_does_not_update() {
    let h = home();
    let r = scan::scan(&h.paths);
    let mut annotated = r.clone();
    update::annotate(&mut annotated, &h.paths, &update::state::Store::default());
    let info =
        |name: &str, harness: &str| find(&annotated, name, harness).update_info.clone().unwrap();
    assert!(
        info("demo", "claude").can_apply,
        "{:?}",
        info("demo", "claude")
    );
    assert!(info("cplug", "copilot").can_apply);
    // The directory marketplace's plugin: not even checked.
    let d = info("dplug", "copilot");
    assert!(!d.can_check && !d.can_apply);
    let err = plan(&h, "dplug", "copilot").unwrap_err();
    assert_eq!(err.code(), "not_updatable");
    assert!(err.to_string().contains("directory"), "{err}");
    // A project's install (another asset of the same key).
    let proj = r
        .assets
        .iter()
        .find(|a| a.name == "demo" && a.scope == acm_core::model::Scope::Project)
        .unwrap();
    let cancel = AtomicBool::new(false);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths: &h.paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let err = update::plugins::plan(&ctx, &r, proj).unwrap_err();
    assert!(err.to_string().contains("project"), "{err}");
    // No CLI on the path.
    let bare = Paths::from_home(&h.home).with_cli_path("");
    let err = plan_with(&bare, "demo", "claude").unwrap_err();
    assert_eq!(err.code(), "not_updatable");
    assert!(err.to_string().contains("claude"), "{err}");
    // The CLI writes elsewhere (CLAUDE_CONFIG_DIR set for the real home).
    let moved = h.paths.clone().with_cli_moved("CLAUDE_CONFIG_DIR");
    let err = plan_with(&moved, "demo", "claude").unwrap_err();
    assert!(err.to_string().contains("CLAUDE_CONFIG_DIR"), "{err}");
    // No installed version: the result could not be checked.
    let file = h.paths.claude_installed_plugins();
    let mut v = read_json(&file);
    v["plugins"]["demo@market"][0]
        .as_object_mut()
        .unwrap()
        .remove("version");
    write_json(&file, &v);
    let mut annotated = scan::scan(&h.paths);
    update::annotate(&mut annotated, &h.paths, &update::state::Store::default());
    let i = find(&annotated, "demo", "claude")
        .update_info
        .clone()
        .unwrap();
    assert!(!i.can_apply);
    assert!(i.reason.unwrap().en().contains("no version"));
    assert!(plan(&h, "demo", "claude").is_err());
}

/// The update plan is made through the common entry, as the server asks.
#[test]
fn the_common_entry_makes_the_plan() {
    let h = home();
    let r = scan::scan(&h.paths);
    let a = find(&r, "demo", "claude");
    let cancel = AtomicBool::new(false);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths: &h.paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let p = rt
        .block_on(update::plan_update::<acm_core::market::net::HttpFetcher>(
            &ctx,
            None,
            &r,
            &PlanRequest {
                asset_id: a.id.clone(),
            },
            &|| {},
        ))
        .unwrap();
    assert_eq!(p.update.unwrap().method, UpdateMethod::ClaudePlugin);
}

// ---- applying -------------------------------------------------------------------------

/// The CLI runs in `~/.acm/run` with the CLIs' environment (Claude Code
/// without telemetry); its answer and the records say it was updated; the
/// backup keeps the files it rewrote; the list says "up to date" after.
#[test]
fn claude_code_updates_a_plugin() {
    let h = home();
    let settings = fs::read(h.paths.claude_settings()).unwrap();
    let installed = fs::read(h.paths.claude_installed_plugins()).unwrap();
    let p = plan(&h, "demo", "claude").unwrap();
    let a = apply(&h, &p).unwrap();
    let o = a.outcome.clone().unwrap();
    assert_eq!(o.kind, OutcomeKind::Updated);
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (Some("1.0.0"), Some("1.1.0"))
    );
    assert!(a.notes.is_empty(), "{:?}", a.notes);
    assert_eq!(version_of(&h, "demo@market"), "1.1.0");
    // The run: its folder and environment.
    let runs = h.runs();
    let run = runs.last().unwrap();
    assert_eq!(
        PathBuf::from(run["cwd"].as_str().unwrap()),
        h.paths.run_dir()
    );
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], "1");
    assert_eq!(run["env"]["DISABLE_AUTOUPDATER"], "1");
    assert_eq!(
        run["env"]["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"],
        Value::Null
    );
    // The backup: the two files as they were, for the record only.
    let m = engine::read_backup(&h.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "applied");
    assert!(m.entries.is_empty());
    let dir = h.paths.backups_dir().join(&p.backup_id);
    assert_eq!(fs::read(dir.join("k0.bin")).unwrap(), installed);
    assert_eq!(fs::read(dir.join("k1.bin")).unwrap(), settings);
    // Restoring it is refused, with the reason.
    let err = engine::plan_restore(&h.paths, &p.backup_id).unwrap_err();
    assert_eq!(err.code(), "not_restorable");
    assert!(err.to_string().contains("CLI"), "{err}");
    // The list: up to date, by the CLI's word.
    let mut r = scan::scan(&h.paths);
    update::annotate(&mut r, &h.paths, &update::state::Store::load(&h.paths));
    assert_eq!(find(&r, "demo", "claude").update, UpdateState::Latest);
    // Nothing is left in `~/.acm/run`.
    assert_eq!(fs::read_dir(h.paths.run_dir()).unwrap().count(), 0);
}

/// Every answer of Claude Code's CLI: up to date and skipped succeed; the
/// others fail with their code, the backup's place and the CLI's output,
/// and nothing is undone.
#[test]
fn claude_code_answers() {
    let h = home();
    let a = apply(&h, &plan(&h, "uptodate", "claude").unwrap()).unwrap();
    let o = a.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::UpToDate);
    assert_eq!(o.to.as_deref(), Some("1.0.0"));

    let a = apply(&h, &plan(&h, "skipped", "claude").unwrap()).unwrap();
    assert_eq!(a.outcome.unwrap().kind, OutcomeKind::Skipped);
    let note = a.notes[0].en().to_string();
    assert!(note.contains("skipped the update"), "{note}");
    for hidden in ["someone", "u:p", "SECRET"] {
        assert!(!note.contains(hidden), "{note}");
    }

    let a = apply(&h, &plan(&h, "flood", "claude").unwrap()).unwrap();
    assert_eq!(
        a.outcome.unwrap().kind,
        OutcomeKind::Updated,
        "the end is kept"
    );

    for (name, code, says) in [
        ("failed", "cli_failed", "failureCode: not_found"),
        ("shown", "cli_refused_command", "needs your approval"),
        ("nojson", "cli_unexpected", "answer (JSON)"),
        ("liar", "cli_failed", "is not 1.1.0"),
        ("extra", "cli_unexpected", "other records"),
        ("enabled", "cli_unexpected", "enabledPlugins"),
    ] {
        let p = plan(&h, name, "claude").unwrap();
        let err = apply(&h, &p).unwrap_err();
        assert_eq!(err.code(), code, "{name}: {err}");
        let en = acm_core::text::Describe::problem(&err)
            .message()
            .en()
            .to_string();
        assert!(en.contains(says), "{name}: {en}");
        assert!(
            en.contains(&format!("~/.acm/backups/{}", p.backup_id)),
            "{name}: {en}"
        );
        assert!(en.contains("has not undone"), "{name}: {en}");
        assert!(!en.contains(&*h.home.to_string_lossy()), "{name}: {en}");
        let m = engine::read_backup(&h.paths, &p.backup_id).unwrap();
        assert_eq!(m.status, "failed", "{name}");
    }
    // Not undone: what the CLI wrote stays.
    assert_eq!(version_of(&h, "demo@market"), "changed-by-the-cli");
    assert_eq!(version_of(&h, "extra@market"), "1.1.0");
}

/// A CLI that leaves a file where it started: a caution, and no CLI starts
/// there again until the folder is empty.
#[test]
fn a_file_left_in_the_run_folder() {
    let h = home();
    let a = apply(&h, &plan(&h, "leaves", "claude").unwrap()).unwrap();
    assert!(
        a.notes.iter().any(|n| n.en().contains("~/.acm/run")),
        "{:?}",
        a.notes
    );
    let calls = h.log("calls.log");
    let err = apply(&h, &plan(&h, "demo", "claude").unwrap()).unwrap_err();
    assert_eq!(err.code(), "not_updatable", "{err}");
    assert!(err.to_string().contains("~/.acm/run"), "{err}");
    assert_eq!(h.log("calls.log"), calls, "the CLI was started");
    fs::remove_file(h.paths.run_dir().join("left-behind.txt")).unwrap();
    apply(&h, &plan(&h, "demo", "claude").unwrap()).unwrap();
}

/// A CLI that does not end is stopped at the command's time limit; nothing
/// is undone, the backup is marked failed.
#[test]
fn an_update_that_hangs_is_stopped() {
    let h = home();
    let mut p = plan(&h, "hang", "claude").unwrap();
    p.commands[0].timeout = Some(Duration::from_secs(2));
    let err = apply(&h, &p).unwrap_err();
    assert_eq!(err.code(), "cli_timeout", "{err}");
    assert!(matches!(err, WriteError::Cli { .. }));
    assert_eq!(
        engine::read_backup(&h.paths, &p.backup_id).unwrap().status,
        "failed"
    );
}

/// The installed record changed after the plan (another update outside
/// acm), the command is not the one planned, or the CLI now resolves to
/// another program: nothing is started.
#[test]
fn a_stale_plan_starts_nothing() {
    let h = home();
    let p = plan(&h, "demo", "claude").unwrap();
    let other = plan(&h, "uptodate", "claude").unwrap();
    let file = h.paths.claude_installed_plugins();
    let mut v = read_json(&file);
    v["plugins"]["demo@market"][0]["lastUpdated"] = json!("2026-11-29T00:00:00.000Z");
    write_json(&file, &v);
    let err = apply(&h, &p).unwrap_err();
    assert_eq!(err.code(), "stale", "{err}");
    assert_eq!(h.log("calls.log"), "", "the CLI was started");
    assert!(
        !h.paths.backups_dir().join(&p.backup_id).exists(),
        "no backup for a plan that was not applied"
    );

    // An approval passed to the CLI (`-y`) is not a command acm makes.
    let mut p = plan(&h, "demo", "claude").unwrap();
    p.commands[0].args.push("-y".into());
    let err = apply(&h, &p).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    assert_eq!(h.log("calls.log"), "");

    // Another `claude` comes first on the path now.
    let p = plan(&h, "demo", "claude").unwrap();
    let pkg = h.stub.join("node_modules/stub");
    fs::copy(pkg.join("claude.js"), pkg.join("other.js")).unwrap();
    let shim = fs::read_to_string(h.stub.join("claude.cmd")).unwrap();
    fs::write(
        h.stub.join("claude.cmd"),
        shim.replace("stub\\claude.js", "stub\\other.js"),
    )
    .unwrap();
    let err = apply(&h, &p).unwrap_err();
    assert_eq!(err.code(), "stale", "{err}");
    assert!(err.to_string().contains("起動先"), "{err}");
    assert_eq!(h.log("calls.log"), "");
    fs::write(h.stub.join("claude.cmd"), shim).unwrap();

    // Another plugin's record changed: not this plan's business.
    let a = apply(&h, &other).unwrap();
    assert_eq!(a.outcome.unwrap().kind, OutcomeKind::UpToDate);
}

/// Copilot: updated (its words name the versions), the environment has no
/// Claude Code variables, and the copies of directory marketplaces' plugins
/// it did not clear stay as they were.
#[test]
fn copilot_updates_a_plugin() {
    let h = home();
    let p = plan(&h, "cplug", "copilot").unwrap();
    let a = apply(&h, &p).unwrap();
    let o = a.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Updated);
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (Some("0.1.0"), Some("0.2.0"))
    );
    assert!(a.notes.is_empty(), "{:?}", a.notes);
    let run = h.runs().pop().unwrap();
    assert_eq!(
        PathBuf::from(run["cwd"].as_str().unwrap()),
        h.paths.run_dir()
    );
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], Value::Null);
    assert_eq!(run["env"]["COPILOT_AUTO_UPDATE"], "false");
    assert!(
        h.h(".copilot/installed-plugins/dirmkt/dplug/plugin.json")
            .is_file()
    );
    let mut r = scan::scan(&h.paths);
    update::annotate(&mut r, &h.paths, &update::state::Store::load(&h.paths));
    assert_eq!(find(&r, "cplug", "copilot").update, UpdateState::Latest);
}

/// Every answer of Copilot's CLI: the copies it clears (and their entries
/// in `enabledPlugins`) are cautions, not failures.
#[test]
fn copilot_answers() {
    let h = home();
    let a = apply(&h, &plan(&h, "uptodate", "copilot").unwrap()).unwrap();
    assert_eq!(a.outcome.unwrap().kind, OutcomeKind::UpToDate);

    let a = apply(&h, &plan(&h, "purge", "copilot").unwrap()).unwrap();
    assert_eq!(a.outcome.unwrap().kind, OutcomeKind::Updated);
    let notes: Vec<String> = a.notes.iter().map(|n| n.en().to_string()).collect();
    assert!(
        notes.iter().any(|n| n.contains("cleared copies")
            && n.contains("~/.copilot/installed-plugins/dirmkt/dplug")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("enabledPlugins") && n.contains("dplug@dirmkt")),
        "{notes:?}"
    );

    for (name, code, says) in [
        ("failed", "cli_failed", "exit code 1"),
        ("broken", "cli_unexpected", "has no version"),
        ("enabled", "cli_unexpected", "enabledPlugins"),
    ] {
        let p = plan(&h, name, "copilot").unwrap();
        let err = apply(&h, &p).unwrap_err();
        assert_eq!(err.code(), code, "{name}: {err}");
        let en = acm_core::text::Describe::problem(&err)
            .message()
            .en()
            .to_string();
        assert!(en.contains(says), "{name}: {en}");
    }
}

/// The P4b switches start Claude Code without telemetry too, as every
/// `claude` acm starts.
#[test]
fn claude_code_switches_without_telemetry() {
    let h = home();
    let r = scan::scan(&h.paths);
    let a = find(&r, "demo", "claude");
    let p = toggle::plan_toggle(
        &h.paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: false,
            harnesses: None,
        },
    )
    .unwrap();
    engine::apply(&h.paths, &p, &Hooks::default()).unwrap();
    let run = h.runs().pop().unwrap();
    assert_eq!(run["args"][1], "disable");
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], "1");
    let p = {
        let r = scan::scan(&h.paths);
        let a = find(&r, "cplug", "copilot");
        toggle::plan_toggle(
            &h.paths,
            &r,
            &Request {
                asset_id: a.id.clone(),
                enabled: false,
                harnesses: None,
            },
        )
        .unwrap()
    };
    engine::apply(&h.paths, &p, &Hooks::default()).unwrap();
    assert_eq!(
        h.runs().pop().unwrap()["env"]["DISABLE_TELEMETRY"],
        Value::Null
    );
}
