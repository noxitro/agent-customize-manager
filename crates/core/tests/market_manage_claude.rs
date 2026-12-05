//! Claude Code's marketplaces (`acm_core::market::manage::claude`, stage M,
//! unit MC): the plans of an addition and a removal (arguments, folder,
//! time limit, kept files, predictions, dependents, other projects, the
//! refusals), the checks right before the command, and the checks of what it
//! left. Everything is in a fake home under a temp dir; the CLI is the
//! stand-in of `cli_stub` only.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use acm_core::cli::RunOutput;
use acm_core::market::catalogs;
use acm_core::market::manage::words::{self, fail, input, plan as say, reason, result};
use acm_core::market::manage::{
    self, Dependent, MarketAction, MarketExpect, MarketPlanRequest, PluginsFate, WriteChange,
};
use acm_core::market::model::{MarketSourceKind, Marketplace};
use acm_core::model::{AssetsResponse, CliState, HarnessId, Scope};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::text::{Describe, Text};
use acm_core::update::OutcomeKind;
use acm_core::write::engine::{self, Applied, Expect, Hooks, Plan, PlanKind, WriteError};
use acm_core::write::subject::{MarketSubject, Subject};

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    stub: PathBuf,
}

/// A fake home whose `claude` is the stand-in.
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

fn write_text(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn write_json(p: &Path, v: &Value) {
    write_text(p, &serde_json::to_string_pretty(v).unwrap());
}

fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}

/// A `marketplace.json` of Claude Code at `file`.
fn manifest(file: &Path, name: &str, plugins: &[&str]) {
    let plugins: Vec<Value> = plugins
        .iter()
        .map(|p| json!({"name": p, "source": format!("./{p}")}))
        .collect();
    write_json(
        file,
        &json!({"name": name, "owner": {"name": "o"}, "plugins": plugins}),
    );
}

impl Home {
    fn started(&self) -> bool {
        self.stub.join("node_modules/stub/calls.log").exists()
    }

    /// What the last stand-in was started with.
    fn last_run(&self) -> Value {
        let text = fs::read_to_string(self.stub.join("node_modules/stub/runs.log")).unwrap();
        serde_json::from_str(text.lines().last().unwrap()).unwrap()
    }

    fn scan(&self) -> AssetsResponse {
        acm_core::scan::scan(&self.paths)
    }

    fn plan(&self, req: &MarketPlanRequest) -> Result<Plan, WriteError> {
        manage::plan(&self.paths, &self.scan(), req, None)
    }

    fn add(&self, source: &str, git_ref: Option<&str>) -> Result<Plan, WriteError> {
        self.plan(&MarketPlanRequest::Add {
            harness: HarnessId::Claude,
            source: source.into(),
            git_ref: git_ref.map(str::to_string),
        })
    }

    fn rows(&self) -> Vec<Marketplace> {
        catalogs::read(&self.paths, &SafeFs::new(&self.paths), HarnessId::Claude).into_rows()
    }

    fn row(&self, name: &str) -> Marketplace {
        self.rows()
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no row {name}: {:?}", self.rows()))
    }

    fn remove(&self, name: &str) -> Result<Plan, WriteError> {
        self.plan(&MarketPlanRequest::Remove {
            harness: HarnessId::Claude,
            marketplace_id: self.row(name).id,
        })
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, plan, &Hooks::default())
    }

    fn marketplaces_dir(&self) -> PathBuf {
        self.paths.claude_dir().join("plugins/marketplaces")
    }

    /// A record of `known_marketplaces.json` with a clone, as Claude Code
    /// writes a github one.
    fn known_github(&self, name: &str, repo: &str) -> Value {
        let at = self.marketplaces_dir().join(name);
        manifest(&at.join(".claude-plugin/marketplace.json"), name, &["a"]);
        json!({
            "source": {"source": "github", "repo": repo},
            "installLocation": at,
            "lastUpdated": "2026-01-01T00:00:00.000Z",
        })
    }

    fn known(&self, v: Value) {
        write_json(&self.paths.claude_known_marketplaces(), &v);
    }

    fn settings(&self, v: Value) {
        write_json(&self.paths.claude_settings(), &v);
    }

    fn installed(&self, v: Value) {
        write_json(&self.paths.claude_installed_plugins(), &v);
    }
}

/// `tools` (declared, with a plugin installed and one only switched off) and
/// `other`, which has a plugin of its own.
fn seeded() -> Home {
    let h = home();
    let tools = h.known_github("tools", "o/tools");
    let other = h.known_github("other", "o/other");
    h.known(json!({"tools": tools, "other": other}));
    h.settings(json!({
        "model": "kept-as-it-is",
        "extraKnownMarketplaces": {
            "tools": {"source": {"source": "github", "repo": "o/tools"}},
            "other": {"source": {"source": "github", "repo": "o/other"}},
        },
        "enabledPlugins": {"a@tools": true, "gone@tools": false, "b@other": true},
    }));
    h.installed(json!({"version": 2, "plugins": {
        "a@tools": [{"scope": "user", "installPath": h.root.join("cache/a"), "version": "1"}],
        "b@other": [{"scope": "user", "installPath": h.root.join("cache/b"), "version": "1"}],
    }}));
    h
}

fn expect_of(plan: &Plan) -> &MarketExpect {
    match &plan.commands[0].expect {
        Expect::Market(m) => m,
        e => panic!("not a marketplace's command: {e:?}"),
    }
}

fn subject_of(plan: &Plan) -> &MarketSubject {
    match &plan.subject {
        Some(Subject::Market(s)) => s,
        s => panic!("not a marketplace's subject: {s:?}"),
    }
}

fn message(e: &WriteError) -> String {
    e.problem().message().en().to_string()
}

fn contains(e: &WriteError, t: &Text) {
    let en = t.en();
    assert!(message(e).contains(en), "{} / {en}", message(e));
}

fn only_backup(h: &Home) -> engine::Manifest {
    let list = engine::list_backups(&h.paths);
    assert_eq!(list.len(), 1, "{list:?}");
    list.into_iter().next().unwrap()
}

// ---- the plan of an addition -----------------------------------------------------------

#[test]
fn an_addition_says_what_it_will_do_and_starts_nothing() {
    let h = home();
    h.settings(json!({"model": "m"}));
    let p = h.add("  owner/tools  ", Some("v1")).unwrap();
    assert_eq!(p.kind, PlanKind::Market);
    assert!(p.changes.is_empty());
    let cmd = &p.commands[0];
    assert_eq!(cmd.program, "claude");
    assert_eq!(cmd.harness, Some(HarnessId::Claude));
    assert_eq!(
        cmd.args,
        [
            "plugin",
            "marketplace",
            "add",
            "--scope",
            "user",
            "--json",
            "--",
            "owner/tools#v1"
        ]
    );
    assert_eq!(cmd.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert_eq!(cmd.timeout, Some(Duration::from_secs(180)));
    assert_eq!(
        p.kept,
        [
            h.paths.claude_settings(),
            h.paths.claude_known_marketplaces()
        ]
    );
    let m = expect_of(&p);
    assert_eq!(m.action, MarketAction::Add);
    assert_eq!(m.name, None, "a remote source is the CLI's to name");
    assert_eq!(
        m.watched,
        [
            h.paths.claude_settings(),
            h.paths.claude_known_marketplaces(),
            h.paths.claude_installed_plugins()
        ]
    );
    // The approval is bound to the source and its ref.
    let other = h.add("owner/tools", None).unwrap();
    assert_ne!(expect_of(&other).digest_parts(), m.digest_parts());

    let info = p.market.as_ref().unwrap();
    assert_eq!(info.name, None);
    assert_eq!(
        info.source_read,
        Some(say::source_read(MarketSourceKind::Github))
    );
    let writes: Vec<(PathBuf, WriteChange)> = info
        .writes
        .iter()
        .map(|w| (w.path.clone(), w.change))
        .collect();
    assert_eq!(
        writes,
        [
            (h.paths.claude_known_marketplaces(), WriteChange::Create),
            (h.paths.claude_settings(), WriteChange::Edit),
            (h.marketplaces_dir(), WriteChange::Create),
            (h.paths.claude_json(), WriteChange::Edit),
        ]
    );
    assert_eq!(info.network.len(), 1);
    assert_eq!(info.network[0].host, "github.com");
    assert_eq!(info.network[0].by, "git");
    assert_eq!(info.network[0].what, say::net_claude_github());
    assert_eq!(info.plugins_fate, None);
    assert_eq!(
        p.title.en(),
        "Add a marketplace (owner/tools) to Claude Code"
    );
    assert_eq!(subject_of(&p).readd, None);
    assert!(!h.started(), "a plan starts nothing");
}

#[test]
fn an_addition_s_predictions_follow_the_kind_of_the_source() {
    let h = home();
    let url = h
        .add("https://example.com/m/marketplace.json", None)
        .unwrap();
    let info = url.market.as_ref().unwrap();
    assert_eq!(info.network[0].host, "example.com");
    assert_eq!(info.network[0].by, "claude");
    assert!(info.writes.iter().any(|w| w.what == say::claude_download()));
    let git = h.add("https://example.com:8443/r/x.git", None).unwrap();
    let info = git.market.as_ref().unwrap();
    assert_eq!(info.network[0].host, "example.com:8443");
    assert_eq!(info.network[0].by, "git");
    assert!(info.writes.iter().any(|w| w.what == say::claude_clone()));

    // A folder: read where it is, nothing fetched, its name known now.
    let folder = h.root.join("src").join("local tools");
    manifest(
        &folder.join(".claude-plugin/marketplace.json"),
        "local-tools",
        &["a", "b"],
    );
    let p = h.add(folder.to_str().unwrap(), None).unwrap();
    let info = p.market.as_ref().unwrap();
    assert_eq!(info.name.as_deref(), Some("local-tools"));
    assert!(info.network.is_empty());
    assert_eq!(info.writes.len(), 3, "{:?}", info.writes);
    assert_eq!(expect_of(&p).name.as_deref(), Some("local-tools"));
    assert_eq!(p.commands[0].args[7], folder.to_str().unwrap());
}

#[test]
fn an_addition_is_refused_before_anything_starts() {
    let h = home();
    // The CLI is not there, or writes elsewhere.
    let add = MarketPlanRequest::Add {
        harness: HarnessId::Claude,
        source: "o/r".into(),
        git_ref: None,
    };
    let mut scan = h.scan();
    scan.cli.claude = CliState::Missing;
    let e = manage::plan(&h.paths, &scan, &add, None).unwrap_err();
    assert_eq!(e.code(), "cli_not_found", "{e}");
    scan.cli.claude = CliState::Moved("CLAUDE_CONFIG_DIR");
    let e = manage::plan(&h.paths, &scan, &add, None).unwrap_err();
    assert_eq!(e.code(), "cli_unsupported", "{e}");
    contains(&e, &words::cli_moved("CLAUDE_CONFIG_DIR", "claude"));

    // What the input check refuses.
    for bad in ["git@github.com:o/r.git", "file:///x", "-x", "~/x"] {
        let e = h.add(bad, None).unwrap_err();
        assert_eq!(e.code(), "market_source_invalid", "{bad}: {e}");
    }

    // A file acm could not check the result in.
    for file in [
        h.paths.claude_settings(),
        h.paths.claude_known_marketplaces(),
        h.paths.claude_installed_plugins(),
    ] {
        write_text(&file, "{ // a comment\n}");
        let e = h.add("o/r", None).unwrap_err();
        assert_eq!(e.code(), "parse", "{}: {e}", file.display());
        assert!(message(&e).contains("not strict JSON"), "{e}");
        fs::remove_file(&file).unwrap();
    }

    // A local name that is registered or declared already.
    let folder = h.root.join("src").join("dup");
    manifest(&folder.join(".claude-plugin/marketplace.json"), "dup", &[]);
    h.known(json!({"Dup": h.known_github("Dup", "o/dup")}));
    let e = h.add(folder.to_str().unwrap(), None).unwrap_err();
    assert_eq!(e.code(), "market_exists", "{e}");
    contains(&e, &input::exists("dup"));
    h.known(json!({}));
    h.settings(json!({"extraKnownMarketplaces": {"dup": {"source": {}}}}));
    let e = h.add(folder.to_str().unwrap(), None).unwrap_err();
    assert_eq!(e.code(), "market_exists", "{e}");

    // Claude Code is not asked for a list.
    let e = h
        .plan(&MarketPlanRequest::List {
            harness: HarnessId::Claude,
        })
        .unwrap_err();
    assert_eq!(e.code(), "unsupported");
    assert!(!h.started());
}

// ---- additions run ------------------------------------------------------------------------

#[test]
fn an_addition_is_checked_and_reported() {
    let h = home();
    h.settings(json!({"model": "m", "enabledPlugins": {"b@other": true}}));
    let p = h.add("owner/tools", None).unwrap();
    let done = h.apply(&p).unwrap();
    let o = done.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.name.as_deref(), Some("tools"));
    assert_eq!(o.marketplace_id, Some(h.row("tools").id));
    assert_eq!(o.readd, None);
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let run = h.last_run();
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], "1");
    assert_eq!(run["env"]["GIT_TERMINAL_PROMPT"], "0");
    assert_eq!(
        fs::canonicalize(run["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(h.paths.run_dir()).unwrap()
    );
    assert_eq!(
        read_json(&h.paths.claude_settings())["model"],
        "m",
        "the rest stays"
    );
    let b = only_backup(&h);
    assert_eq!(b.status, "applied");
    assert_eq!(b.kept.len(), 2);
    assert!(b.entries.is_empty());
}

#[test]
fn a_folder_and_a_file_are_added() {
    let h = home();
    let folder = h.root.join("src").join("local");
    manifest(
        &folder.join(".claude-plugin/marketplace.json"),
        "local-tools",
        &["a", "b"],
    );
    let done = h
        .apply(&h.add(folder.to_str().unwrap(), None).unwrap())
        .unwrap();
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Added);
    let file = h.root.join("src").join("one.json");
    manifest(&file, "one-file", &["a"]);
    let done = h
        .apply(&h.add(file.to_str().unwrap(), None).unwrap())
        .unwrap();
    assert!(done.notes.is_empty(), "{:?}", done.notes);
}

/// A local source is looked at again right before the CLI starts.
#[test]
fn a_local_addition_that_changed_is_stale() {
    let h = home();
    let folder = h.root.join("src").join("local");
    let file = folder.join(".claude-plugin/marketplace.json");
    manifest(&file, "local-tools", &[]);
    let p = h.add(folder.to_str().unwrap(), None).unwrap();
    // Registered since.
    h.settings(json!({"extraKnownMarketplaces": {"local-tools": {"source": {}}}}));
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    fs::remove_file(h.paths.claude_settings()).unwrap();
    // Another name in the manifest since.
    manifest(&file, "renamed", &[]);
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    // Gone since.
    fs::remove_file(&file).unwrap();
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    assert!(!h.started());
    assert!(engine::list_backups(&h.paths).is_empty());
}

/// Whether it was there already is decided from the files (stage M's
/// decision P2-14), and no undo is offered then (P1-5: the outcome is not
/// `added`).
#[test]
fn one_that_was_there_is_said_to_be_so() {
    // Declared: the CLI changes nothing.
    let h = home();
    h.known(json!({"tools": h.known_github("tools", "already/tools")}));
    h.settings(json!({"extraKnownMarketplaces": {
        "tools": {"source": {"source": "github", "repo": "already/tools"}},
    }}));
    let before = fs::read(h.paths.claude_known_marketplaces()).unwrap();
    let done = h.apply(&h.add("already/tools", None).unwrap()).unwrap();
    let o = done.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::AlreadyAdded);
    assert_eq!(o.name.as_deref(), Some("tools"));
    assert_eq!(o.marketplace_id, Some(h.row("tools").id));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert_eq!(
        fs::read(h.paths.claude_known_marketplaces()).unwrap(),
        before
    );

    // Fetched without a declaration, and left so.
    let h = home();
    h.known(json!({"tools": h.known_github("tools", "already/tools")}));
    let done = h.apply(&h.add("already/tools", None).unwrap()).unwrap();
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::AlreadyAdded);
    assert!(done.notes.is_empty(), "{:?}", done.notes);

    // Fetched without a declaration, and declared now (the CLI wrote it
    // again): still there already, and said so.
    let h = home();
    h.known(json!({"tools": h.known_github("tools", "owner/tools")}));
    let done = h.apply(&h.add("owner/tools", None).unwrap()).unwrap();
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::AlreadyAdded);
    assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
    assert!(done.notes[0].en().contains("A declaration of “tools”"));

    // The name was another source's, and the CLI took the new one.
    let h = home();
    h.known(json!({"tools": h.known_github("tools", "another/tools")}));
    let done = h.apply(&h.add("owner/tools", None).unwrap()).unwrap();
    let o = done.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Added);
    // Removing the row would not bring the old source back: nothing to undo.
    assert_eq!(o.marketplace_id, None);
    assert!(done.notes.contains(&result::source_changed()));

    // The name is another source's, and the CLI changed nothing.
    let h = home();
    h.known(json!({"tools": h.known_github("tools", "another/tools")}));
    h.settings(json!({"extraKnownMarketplaces": {
        "tools": {"source": {"source": "github", "repo": "another/tools"}},
    }}));
    let e = h.apply(&h.add("already/tools", None).unwrap()).unwrap_err();
    assert_eq!(e.code(), "cli_failed", "{e}");
    contains(
        &e,
        &fail::source_differs("~/.claude/plugins/known_marketplaces.json", "tools"),
    );
}

#[test]
fn an_addition_that_did_not_do_what_was_asked_fails() {
    let run = |source: &str| {
        let h = home();
        h.settings(json!({"model": "m", "theme": "t"}));
        h.known(json!({"other": h.known_github("other", "o/other")}));
        let r = h.apply(&h.add(source, None).unwrap());
        (h, r)
    };
    let failed = |source: &str, code: &str| {
        let (h, r) = run(source);
        let e = r.unwrap_err();
        assert_eq!(e.code(), code, "{source}: {e}");
        assert_eq!(only_backup(&h).status, "failed");
        e
    };
    // Claude Code's failure codes.
    let e = failed("perm/x", "cli_failed");
    contains(&e, &fail::claude(Some("error_permission"), ""));
    let shown = format!("{:?}", e.problem());
    assert!(
        !shown.contains("SECRET") && !shown.contains("u:p@"),
        "{shown}"
    );
    let e = failed("invalid/x", "cli_failed");
    contains(&e, &fail::claude(Some("invalid_source"), ""));
    let e = failed("notconf/x", "cli_failed");
    contains(&e, &fail::claude(Some("not_configured"), ""));
    // Success said, nothing written.
    let e = failed("noop/x", "cli_failed");
    contains(
        &e,
        &fail::not_recorded("~/.claude/plugins/known_marketplaces.json", "x"),
    );
    // Something else changed too.
    let e = failed("extra/x", "cli_unexpected");
    contains(&e, &fail::other_values_changed("~/.claude/settings.json"));
    // No answer to read.
    let e = failed("oldjson/x", "cli_unexpected");
    assert!(message(&e).contains("JSON"), "{e}");

    // The order of the keys does not count; the answer is the last line.
    for source in ["reorder/x", "flood/x"] {
        let (_h, r) = run(source);
        assert_eq!(
            r.unwrap().outcome.unwrap().kind,
            OutcomeKind::Added,
            "{source}"
        );
    }

    // Stopped at its time limit.
    let h = home();
    let mut p = h.add("hang/x", None).unwrap();
    p.commands[0].timeout = Some(Duration::from_secs(3));
    let e = h.apply(&p).unwrap_err();
    assert_eq!(e.code(), "cli_timeout", "{e}");
}

// ---- the plan of a removal -----------------------------------------------------------

#[test]
fn a_removal_lists_what_goes_with_it() {
    let h = seeded();
    // Projects of `~/.claude.json`: two that name `tools`, one that does
    // not, a share, and the home itself (its settings are the user's).
    let project = |name: &str, file: &str, v: Value| {
        let dir = h.root.join(name);
        write_json(&dir.join(".claude").join(file), &v);
        dir
    };
    let a = project(
        "proj-a",
        "settings.json",
        json!({"extraKnownMarketplaces": {"tools": {}}}),
    );
    let b = project(
        "proj-b",
        "settings.local.json",
        json!({"enabledPlugins": {"x@Tools": false}}),
    );
    let c = project(
        "proj-c",
        "settings.json",
        json!({"enabledPlugins": {"x@other": true}}),
    );
    let mut projects = serde_json::Map::new();
    for p in [
        a.to_string_lossy().replace('\\', "/"),
        b.to_string_lossy().into_owned(),
        c.to_string_lossy().into_owned(),
        r"\\server\share\project".to_string(),
        h.root.to_string_lossy().into_owned(),
    ] {
        projects.insert(p, json!({}));
    }
    write_json(&h.paths.claude_json(), &json!({"projects": projects}));
    let claude_json = fs::read(h.paths.claude_json()).unwrap();

    let p = h.remove("tools").unwrap();
    let cmd = &p.commands[0];
    assert_eq!(
        cmd.args,
        ["plugin", "marketplace", "remove", "--json", "--", "tools"]
    );
    assert_eq!(cmd.timeout, Some(Duration::from_secs(90)));
    assert_eq!(cmd.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert_eq!(
        p.kept,
        [
            h.paths.claude_settings(),
            h.paths.claude_known_marketplaces(),
            h.paths.claude_installed_plugins()
        ]
    );
    let dependents = [
        Dependent {
            key: "a@tools".into(),
            scope: Some(Scope::User),
            project: None,
            enabled: Some(true),
            installed: true,
        },
        Dependent {
            key: "gone@tools".into(),
            scope: Some(Scope::User),
            project: None,
            enabled: Some(false),
            installed: false,
        },
    ];
    let m = expect_of(&p);
    assert_eq!(m.dependents, dependents);
    assert_eq!(m.gone, [h.marketplaces_dir().join("tools")]);
    assert_eq!(m.watched, p.kept);
    assert_eq!(m.fingerprint.len(), 64);

    let info = p.market.as_ref().unwrap();
    assert_eq!(info.plugins, dependents);
    assert_eq!(info.plugins_fate, Some(PluginsFate::Uninstalled));
    let others = info.other_projects.as_ref().unwrap();
    assert_eq!(others.count, 2, "{others:?}");
    assert_eq!(others.shown.len(), 2);
    assert!(info.network.is_empty());
    assert_eq!(
        info.cautions,
        [
            say::git_copy_goes("~/.claude/plugins/marketplaces/tools"),
            say::old_cache_goes(),
            say::saved_options_may_go(),
            say::other_projects(2),
        ]
    );
    let writes: Vec<(PathBuf, WriteChange)> = info
        .writes
        .iter()
        .map(|w| (w.path.clone(), w.change))
        .collect();
    assert_eq!(
        writes,
        [
            (h.paths.claude_known_marketplaces(), WriteChange::Edit),
            (h.paths.claude_settings(), WriteChange::Edit),
            (h.paths.claude_installed_plugins(), WriteChange::Edit),
            (h.marketplaces_dir().join("tools"), WriteChange::Delete),
            (h.paths.claude_json(), WriteChange::Edit),
        ]
    );
    let s = subject_of(&p);
    assert_eq!(s.removed, ["a@tools", "gone@tools"]);
    let readd = s.readd.as_ref().unwrap();
    assert_eq!((readd.source(), readd.git_ref()), ("o/tools", None));
    assert_eq!(
        p.title.en(),
        "Remove the marketplace “tools” from Claude Code"
    );
    // Read only.
    assert_eq!(fs::read(h.paths.claude_json()).unwrap(), claude_json);
    assert!(!h.started());
}

/// The projects looked into are the first 200 on this PC.
#[test]
fn other_projects_are_looked_into_up_to_a_limit() {
    let h = seeded();
    let dirs: Vec<PathBuf> = (0..201).map(|i| h.root.join(format!("p{i:03}"))).collect();
    let mut projects = serde_json::Map::new();
    for d in &dirs {
        projects.insert(d.to_string_lossy().into_owned(), json!({}));
    }
    write_json(&h.paths.claude_json(), &json!({"projects": projects}));
    let declare = |d: &Path| {
        write_json(
            &d.join(".claude/settings.json"),
            &json!({"extraKnownMarketplaces": {"tools": {}}}),
        );
    };
    declare(&dirs[200]);
    let p = h.remove("tools").unwrap();
    assert_eq!(p.market.as_ref().unwrap().other_projects, None);
    declare(&dirs[199]);
    for d in &dirs[..6] {
        declare(d);
    }
    let p = h.remove("tools").unwrap();
    let others = p.market.unwrap().other_projects.unwrap();
    assert_eq!(others.count, 7);
    assert_eq!(others.shown.len(), 5);
}

#[test]
fn cautions_follow_the_kind_of_the_marketplace() {
    let h = home();
    let official = h.known_github(
        "claude-plugins-official",
        "anthropics/claude-plugins-official",
    );
    let folder = h.root.join("src").join("local");
    manifest(
        &folder.join(".claude-plugin/marketplace.json"),
        "local-tools",
        &[],
    );
    let downloaded = h.marketplaces_dir().join("from-url.json");
    manifest(&downloaded, "from-url", &[]);
    let mut sub = h.known_github("sub", "o/sub");
    sub["source"]["path"] = json!(".claude-plugin/marketplace.json");
    h.known(json!({
        "claude-plugins-official": official,
        "local-tools": {"source": {"source": "directory", "path": folder}, "installLocation": folder},
        "from-url": {
            "source": {"source": "url", "url": "https://example.com/marketplace.json"},
            "installLocation": downloaded,
        },
        "sub": sub,
    }));
    let cautions = |name: &str| {
        let p = h.remove(name).unwrap();
        (p.market.as_ref().unwrap().cautions.clone(), p)
    };
    let (c, _) = cautions("claude-plugins-official");
    assert_eq!(
        c,
        [
            say::claude_official_removal(),
            say::claude_may_add_again(),
            say::git_copy_goes("~/.claude/plugins/marketplaces/claude-plugins-official"),
        ]
    );
    // A folder is not touched, and can be added again.
    let (c, p) = cautions("local-tools");
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].en().contains("is not touched"), "{c:?}");
    assert!(expect_of(&p).gone.is_empty());
    assert_eq!(
        subject_of(&p)
            .readd
            .as_ref()
            .map(|r| r.source().to_string()),
        Some(folder.to_string_lossy().into_owned())
    );
    // Nothing installed: nothing of the plugins to warn of, and no git copy
    // for a downloaded file (its removal is among the writes).
    let (c, p) = cautions("from-url");
    assert!(c.is_empty(), "{c:?}");
    assert_eq!(expect_of(&p).gone, std::slice::from_ref(&downloaded));
    // A record with a place inside the repository cannot be typed again.
    let (_, p) = cautions("sub");
    assert_eq!(subject_of(&p).readd, None);
    assert_eq!(expect_of(&p).source, None);
}

#[test]
fn a_removal_acm_does_not_make_is_refused() {
    let h = seeded();
    // Installed in a project too: the CLI would take that record away.
    h.installed(json!({"version": 2, "plugins": {
        "a@tools": [
            {"scope": "user"},
            {"scope": "project", "projectPath": h.root.join("proj")},
        ],
    }}));
    let e = h.remove("tools").unwrap_err();
    assert_eq!(e.code(), "market_not_removable", "{e}");
    contains(&e, &reason::project_installs());
    let row = h.row("tools");
    assert!(!row.removable);
    // Drawn under the command, not among the notes (stage M's review).
    assert_eq!(row.caution, Some(reason::project_folder_warning()));
    assert!(!row.messages.contains(&reason::project_folder_warning()));
    let manual = row.manual.unwrap();
    assert!(
        manual.contains(r"Push-Location $HOME\.acm\run")
            && manual.contains("claude plugin marketplace remove -- tools")
            && manual.ends_with("Pop-Location"),
        "{manual}"
    );
    // The same for a local one; another marketplace stays removable.
    h.installed(json!({"version": 2, "plugins": {"a@tools": [{"scope": "local"}]}}));
    assert_eq!(
        h.remove("tools").unwrap_err().code(),
        "market_not_removable"
    );
    assert!(h.remove("other").is_ok());

    // Declared only, and the built-in directory.
    h.settings(json!({"extraKnownMarketplaces": {
        "ghost": {"source": {"source": "github", "repo": "o/ghost"}},
    }}));
    write_json(
        &h.paths.claude_plugin_directory_state(),
        &json!({"enabled": true}),
    );
    for name in ["ghost", "anthropic-plugin-directory"] {
        let e = h.remove(name).unwrap_err();
        assert_eq!(e.code(), "market_not_removable", "{name}: {e}");
    }

    // A row that is not in the list.
    let e = h
        .plan(&MarketPlanRequest::Remove {
            harness: HarnessId::Claude,
            marketplace_id: "0123456789abcdef".into(),
        })
        .unwrap_err();
    assert_eq!(e.code(), "market_not_found", "{e}");
    contains(&e, &reason::not_found());

    // Settings acm cannot compare after the run.
    write_text(&h.paths.claude_settings(), "{ // comment\n}");
    assert_eq!(h.remove("other").unwrap_err().code(), "parse");

    // The CLI is not there.
    let mut scan = h.scan();
    scan.cli.claude = CliState::Missing;
    let req = MarketPlanRequest::Remove {
        harness: HarnessId::Claude,
        marketplace_id: h.row("other").id,
    };
    let e = manage::plan(&h.paths, &scan, &req, None).unwrap_err();
    assert_eq!(e.code(), "cli_not_found");
    assert!(!h.started());
}

// ---- removals run --------------------------------------------------------------------

#[test]
fn a_removal_is_checked_and_can_be_added_again() {
    let h = seeded();
    let p = h.remove("tools").unwrap();
    let id = h.row("tools").id;
    let done = h.apply(&p).unwrap();
    let o = done.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert_eq!(o.name.as_deref(), Some("tools"));
    assert_eq!(o.marketplace_id, Some(id));
    let readd = o.readd.unwrap();
    assert_eq!(readd.harness(), HarnessId::Claude);
    assert_eq!(readd.source(), "o/tools");
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert_eq!(h.last_run()["env"]["DISABLE_TELEMETRY"], "1");
    let settings = read_json(&h.paths.claude_settings());
    assert_eq!(settings["enabledPlugins"], json!({"b@other": true}));
    assert_eq!(settings["model"], "kept-as-it-is");
    assert!(!h.marketplaces_dir().join("tools").exists());
    let b = only_backup(&h);
    assert_eq!(b.status, "applied");
    assert_eq!(b.kept.len(), 3);
    // What the record gives is a source an addition takes.
    h.add(readd.source(), readd.git_ref()).unwrap();
}

/// A row, its records or its dependents that changed after the plan: stale,
/// and nothing is started. `lastUpdated` alone is no change.
#[test]
fn a_removal_that_changed_is_stale() {
    let stale = |change: &dyn Fn(&Home)| {
        let h = seeded();
        let p = h.remove("tools").unwrap();
        change(&h);
        let e = h.apply(&p).unwrap_err();
        assert_eq!(e.code(), "stale", "{e}");
        assert!(!h.started());
        assert!(engine::list_backups(&h.paths).is_empty());
    };
    let edit = |file: PathBuf, f: &dyn Fn(&mut Value)| {
        let mut v = read_json(&file);
        f(&mut v);
        write_json(&file, &v);
    };
    stale(&|h| {
        edit(h.paths.claude_settings(), &|v| {
            v["enabledPlugins"]["new@tools"] = json!(true)
        })
    });
    stale(&|h| {
        edit(h.paths.claude_installed_plugins(), &|v| {
            v["plugins"]["a@tools"] = json!([{"scope": "project", "projectPath": "x"}])
        })
    });
    stale(&|h| {
        edit(h.paths.claude_known_marketplaces(), &|v| {
            v["tools"]["source"]["repo"] = json!("o/else")
        })
    });
    stale(&|h| {
        edit(h.paths.claude_known_marketplaces(), &|v| {
            v.as_object_mut().unwrap().remove("tools");
        })
    });

    let h = seeded();
    let p = h.remove("tools").unwrap();
    edit(h.paths.claude_known_marketplaces(), &|v| {
        v["tools"]["lastUpdated"] = json!("2026-02-02T00:00:00.000Z")
    });
    assert_eq!(
        h.apply(&p).unwrap().outcome.unwrap().kind,
        OutcomeKind::Removed
    );
}

#[test]
fn a_removal_that_did_not_do_what_was_asked_fails() {
    // The stand-in chooses its behaviour by the name's first word.
    let named = |name: &str| {
        let h = home();
        h.known(
            json!({name: h.known_github(name, "o/x"), "other": h.known_github("other", "o/other")}),
        );
        h.settings(json!({"model": "m", "theme": "t"}));
        let r = h.apply(&h.remove(name).unwrap());
        (h, r)
    };
    let (h, r) = named("noop-tools");
    let e = r.unwrap_err();
    assert_eq!(e.code(), "cli_failed", "{e}");
    contains(
        &e,
        &fail::still_recorded("~/.claude/plugins/known_marketplaces.json", "noop-tools"),
    );
    assert_eq!(only_backup(&h).status, "failed");
    let (_h, r) = named("extra-tools");
    let e = r.unwrap_err();
    assert_eq!(e.code(), "cli_unexpected", "{e}");
    contains(&e, &fail::other_values_changed("~/.claude/settings.json"));
    let (_h, r) = named("reorder-tools");
    assert_eq!(r.unwrap().outcome.unwrap().kind, OutcomeKind::Removed);
    let (_h, r) = named("notconf-tools");
    contains(&r.unwrap_err(), &fail::claude(Some("not_configured"), ""));
}

/// What the check after a removal makes of the files, without the CLI: the
/// answers and the files are made here.
#[test]
fn the_check_after_a_removal_compares_values() {
    let ok = RunOutput {
        code: Some(0),
        stdout: "removed\n{\"command\":\"marketplace-remove\",\"outcome\":\"ok\"}\n".into(),
        stderr: String::new(),
        truncated: false,
    };
    // `change` is made to the files in the CLI's place.
    let check = |out: &RunOutput, change: &dyn Fn(&Home, &mut [Value; 3])| {
        let h = seeded();
        let p = h.remove("tools").unwrap();
        let cmd = &p.commands[0];
        let before = manage::precheck(&h.paths, cmd).unwrap();
        let files = [
            h.paths.claude_settings(),
            h.paths.claude_known_marketplaces(),
            h.paths.claude_installed_plugins(),
        ];
        let mut v = [
            read_json(&files[0]),
            read_json(&files[1]),
            read_json(&files[2]),
        ];
        v[0].as_object_mut().unwrap()["extraKnownMarketplaces"]
            .as_object_mut()
            .unwrap()
            .remove("tools");
        let enabled = v[0]["enabledPlugins"].as_object_mut().unwrap();
        enabled.remove("a@tools");
        enabled.remove("gone@tools");
        v[1].as_object_mut().unwrap().remove("tools");
        v[2]["plugins"].as_object_mut().unwrap().remove("a@tools");
        change(&h, &mut v);
        for (file, v) in files.iter().zip(&v) {
            write_json(file, v);
        }
        manage::verify(&h.paths, cmd, expect_of(&p), out, &before)
    };
    // The copy is still there: a caution.
    let v = check(&ok, &|_, _| {}).unwrap();
    assert_eq!(
        v.notes,
        [result::copy_left("~/.claude/plugins/marketplaces/tools")]
    );
    assert_eq!(v.outcome.unwrap().kind, OutcomeKind::Removed);
    // Gone, and other records' times moved: nothing to say.
    let v = check(&ok, &|h, v| {
        fs::remove_dir_all(h.marketplaces_dir().join("tools")).unwrap();
        v[1]["other"]["lastUpdated"] = json!("2026-03-03T00:00:00.000Z");
    })
    .unwrap();
    assert!(v.notes.is_empty(), "{:?}", v.notes);
    // Something of it left.
    for (change, file) in [
        (
            (&|v: &mut [Value; 3]| v[0]["enabledPlugins"]["a@tools"] = json!(false))
                as &dyn Fn(&mut [Value; 3]),
            "~/.claude/settings.json",
        ),
        (
            &|v| v[2]["plugins"]["a@tools"] = json!([{"scope": "user"}]),
            "~/.claude/plugins/installed_plugins.json",
        ),
    ] {
        let e = check(&ok, &|_, v| change(v)).unwrap_err();
        assert_eq!(e.code(), "cli_failed", "{e}");
        contains(&e, &fail::still_recorded(file, "tools"));
    }
    // Something else changed.
    for (change, file) in [
        (
            (&|v: &mut [Value; 3]| v[0]["enabledPlugins"]["b@other"] = json!(false))
                as &dyn Fn(&mut [Value; 3]),
            "~/.claude/settings.json",
        ),
        (
            &|v| v[1]["other"]["source"]["repo"] = json!("o/else"),
            "~/.claude/plugins/known_marketplaces.json",
        ),
        (
            &|v| v[2]["plugins"]["b@other"] = json!([]),
            "~/.claude/plugins/installed_plugins.json",
        ),
    ] {
        let e = check(&ok, &|_, v| change(v)).unwrap_err();
        assert_eq!(e.code(), "cli_unexpected", "{e}");
        contains(&e, &fail::other_values_changed(file));
    }
    // Ended with an error and said nothing acm reads.
    let broke = RunOutput {
        code: Some(1),
        stdout: "something broke\n".into(),
        stderr: String::new(),
        truncated: false,
    };
    let e = check(&broke, &|_, _| {}).unwrap_err();
    assert_eq!(e.code(), "cli_failed");
    assert!(message(&e).contains("exit code 1"), "{e}");
}

/// Only the command a plan made is started.
#[test]
fn another_command_is_not_started() {
    let h = seeded();
    let mut p = h.remove("tools").unwrap();
    p.commands[0].args.push("--scope".into());
    assert_eq!(h.apply(&p).unwrap_err().code(), "unsupported");
    let mut p = h.add("o/r", None).unwrap();
    *p.commands[0].args.last_mut().unwrap() = "o/other".into();
    assert_eq!(h.apply(&p).unwrap_err().code(), "unsupported");
    assert!(!h.started());
}

/// A removal may delete the saved options of the marketplace's plugins (the
/// confirmation says so): that is not a failure, and the options of other
/// marketplaces still have to stay.
#[test]
fn a_removal_may_take_the_saved_options_of_its_plugins() {
    let both = json!({"a@tools": {"options": {"k": 1}}, "b@other": {"options": {"k": 2}}});
    let only = json!({"a@tools": {"options": {"k": 1}}});
    for (configs, left) in [
        (both, Some(json!({"b@other": {"options": {"k": 2}}}))),
        (only, None),
    ] {
        let h = seeded();
        let mut settings = read_json(&h.paths.claude_settings());
        settings["pluginConfigs"] = configs;
        h.settings(settings);
        let plan = h.remove("tools").unwrap();
        let writes = &plan.market.as_ref().unwrap().writes;
        let said = say::claude_options_removed("tools");
        assert!(
            writes.iter().any(|w| w.what.en().contains(said.en())),
            "{writes:?}"
        );
        let done = h.apply(&plan).unwrap();
        assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
        let after = read_json(&h.paths.claude_settings());
        assert_eq!(after.get("pluginConfigs").cloned(), left);
        assert_eq!(after["model"], "kept-as-it-is");
    }
}

/// The input is checked before anything else: a source with a token is
/// refused in the form even when the CLI cannot be used.
#[test]
fn a_source_with_a_token_is_refused_before_the_cli_is_looked_at() {
    let h = home();
    fs::remove_file(h.stub.join("claude.cmd")).unwrap();
    for source in [
        "https://user:TOKEN@example.com/x.git",
        "https://example.com/m.json?token=TOKEN",
    ] {
        let e = h.add(source, None).unwrap_err();
        assert_eq!(e.code(), "market_source_invalid", "{source}: {e}");
        assert!(!message(&e).contains("TOKEN"), "{e}");
    }
}

/// A source acm would not pass to the CLI: removing it cannot be reversed
/// with acm, and the plan says where the source is.
#[test]
fn a_removal_acm_cannot_reverse_says_so() {
    let h = seeded();
    assert!(
        h.remove("tools")
            .unwrap()
            .market
            .unwrap()
            .no_readd
            .is_none()
    );
    let h = home();
    let mut record = h.known_github("tools", "o/tools");
    record["source"] = json!({"source": "git", "url": "git@example.com:o/tools.git"});
    h.known(json!({"tools": record}));
    let plan = h.remove("tools").unwrap();
    let said = plan.market.as_ref().unwrap().no_readd.clone().unwrap();
    assert!(
        said.en().contains("known_marketplaces.json"),
        "{}",
        said.en()
    );
    assert!(subject_of(&plan).readd.is_none());
}
