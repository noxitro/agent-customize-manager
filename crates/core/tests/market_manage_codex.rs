//! Codex's marketplaces (stage M, unit MX): the plans of an addition and a
//! removal (arguments, folder, time limits, predicted writes, connections,
//! cautions, the plugins that stay), what stops a command before it starts,
//! and the check of what it left. In a fake home with the stand-in CLIs of
//! `cli_stub` only: no real CLI and no network.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use acm_core::cli::RunOutput;
use acm_core::market::catalogs;
use acm_core::market::manage::{
    self, MarketAction, MarketBefore, MarketExpect, MarketPlanRequest, PluginsFate, WriteChange,
    words,
};
use acm_core::market::model::{MarketSourceKind, Marketplace, MarketplaceLayer};
use acm_core::model::HarnessId;
use acm_core::paths::Paths;
use acm_core::safefs::{SafeFs, normalize};
use acm_core::scan;
use acm_core::text::{Describe, has_japanese};
use acm_core::update::OutcomeKind;
use acm_core::write::display;
use acm_core::write::engine::{
    self, Applied, CliCommand, Expect, Hooks, Plan, PlanKind, Snap, WriteError,
};
use acm_core::write::subject::Subject;

const CODEX: HarnessId = HarnessId::Codex;

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    stub: PathBuf,
}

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

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn add(source: &str, git_ref: Option<&str>) -> MarketPlanRequest {
    MarketPlanRequest::Add {
        harness: CODEX,
        source: source.into(),
        git_ref: git_ref.map(str::to_string),
    }
}

fn remove(id: &str) -> MarketPlanRequest {
    MarketPlanRequest::Remove {
        harness: CODEX,
        marketplace_id: id.into(),
    }
}

fn expect_of(cmd: &CliCommand) -> &MarketExpect {
    match &cmd.expect {
        Expect::Market(m) => m,
        other => panic!("not a marketplace's command: {other:?}"),
    }
}

/// Both languages, no Japanese in the English.
fn both(e: &WriteError) -> (String, String) {
    let t = e.problem().message();
    assert!(has_japanese(t.ja()), "{}", t.ja());
    assert!(!has_japanese(t.en()), "{}", t.en());
    (t.ja().to_string(), t.en().to_string())
}

impl Home {
    fn config(&self) -> PathBuf {
        self.paths.codex_config()
    }

    fn write_config(&self, text: &str) {
        write(&self.config(), text);
    }

    fn config_text(&self) -> String {
        fs::read_to_string(self.config()).unwrap_or_default()
    }

    fn entry(&self, name: &str) -> Option<toml::Value> {
        let t: toml::Table = toml::from_str(&self.config_text()).unwrap();
        t.get("marketplaces")?.get(name).cloned()
    }

    /// A folder marketplace of Codex named `name`.
    fn folder(&self, name: &str) -> PathBuf {
        let dir = self.root.join("sources").join(name);
        write(
            &dir.join(".agents/plugins/marketplace.json"),
            &json!({"name": name, "plugins": []}).to_string(),
        );
        dir
    }

    /// A registered git marketplace with its clone.
    fn git_market(&self, name: &str) -> PathBuf {
        let clone = self.paths.codex_installed_marketplaces().join(name);
        write(
            &clone.join(".agents/plugins/marketplace.json"),
            &json!({"name": name, "plugins": []}).to_string(),
        );
        clone
    }

    fn rows(&self) -> Vec<Marketplace> {
        catalogs::read(&self.paths, &SafeFs::new(&self.paths), CODEX).into_rows()
    }

    fn row(&self, name: &str) -> Marketplace {
        self.rows()
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no row {name}"))
    }

    fn try_plan(&self, req: &MarketPlanRequest) -> Result<Plan, WriteError> {
        let scan = scan::scan(&self.paths);
        manage::plan(&self.paths, &scan, req, None)
    }

    fn plan(&self, req: &MarketPlanRequest) -> Plan {
        self.try_plan(req).unwrap()
    }

    fn refused(&self, req: &MarketPlanRequest, code: &str) -> (String, String) {
        let e = self.try_plan(req).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        both(&e)
    }

    fn removal(&self, name: &str) -> Plan {
        self.plan(&remove(&self.row(name).id))
    }

    fn apply(&self, p: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, p, &Hooks::default())
    }

    /// The failure of applying `p`: its code, its sentences in English and
    /// the CLI's output.
    fn failure(&self, p: &Plan, code: &str) -> (String, String) {
        let e = self.apply(p).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        let output = match &e {
            WriteError::Cli { output, .. } => output.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let (_, en) = both(&e);
        (en, output)
    }

    /// The calls of the stand-ins so far.
    fn calls(&self) -> Vec<Vec<String>> {
        let log = self.stub.join("node_modules/stub/calls.log");
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn last_run(&self) -> Value {
        let log = self.stub.join("node_modules/stub/runs.log");
        let text = fs::read_to_string(log).unwrap();
        serde_json::from_str(text.lines().last().unwrap()).unwrap()
    }

    /// [`manage::verify`] alone: the config was `before`, is as written now,
    /// and the CLI answered `stdout` with exit 0.
    fn check(
        &self,
        p: &Plan,
        before: Option<&str>,
        stdout: &Value,
        stderr: &str,
    ) -> Result<manage::Verified, WriteError> {
        let cmd = &p.commands[0];
        let snap = match before {
            Some(t) => Snap::File(t.as_bytes().to_vec()),
            None => Snap::Absent,
        };
        let before = MarketBefore {
            files: vec![(self.config(), snap)],
        };
        let out = RunOutput {
            code: Some(0),
            stdout: format!("{}\n", serde_json::to_string_pretty(stdout).unwrap()),
            stderr: stderr.into(),
            truncated: false,
        };
        manage::verify(&self.paths, cmd, expect_of(cmd), &out, &before)
    }
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn texts(t: &[acm_core::text::Text]) -> Vec<&str> {
    t.iter().map(|t| t.en()).collect()
}

// ---- adding ---------------------------------------------------------------------------

/// A folder: the command, the predictions and the approval; applying it
/// registers it, as Codex writes it (`\\?\`), and keeps a copy of what was.
#[test]
fn a_folder_is_added_and_checked() {
    let h = home();
    let dir = h.folder("tools");
    let p = h.plan(&add(&path_text(&dir), None));
    assert!(h.calls().is_empty(), "planning started a CLI");

    assert_eq!(p.kind, PlanKind::Market);
    assert!(p.changes.is_empty());
    assert_eq!(p.kept, [h.config()]);
    assert_eq!(
        p.title.en(),
        "Add the marketplace “tools” to Codex",
        "{}",
        p.title.ja()
    );
    let [cmd] = p.commands.as_slice() else {
        panic!("one command: {:?}", p.commands);
    };
    assert_eq!(cmd.program, "codex");
    assert_eq!(cmd.harness, Some(CODEX));
    assert_eq!(
        cmd.args,
        ["plugin", "marketplace", "add", &path_text(&dir), "--json"]
    );
    assert_eq!(cmd.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert_eq!(cmd.timeout, Some(Duration::from_secs(180)));
    let m = expect_of(cmd);
    assert_eq!(m.action, MarketAction::Add);
    assert_eq!(m.name.as_deref(), Some("tools"));
    assert_eq!(m.watched, [h.config()]);
    assert!(!m.force && m.dependents.is_empty() && m.gone.is_empty());

    let info = p.market.as_ref().unwrap();
    let writes: Vec<_> = info
        .writes
        .iter()
        .map(|w| (w.path.clone(), w.change))
        .collect();
    assert_eq!(
        writes,
        [
            (h.config(), WriteChange::Create),
            (h.paths.codex_dir().join("tmp"), WriteChange::Create),
        ]
    );
    assert!(info.writes[0].what.en().contains("LF"), "{info:?}");
    assert!(info.writes[0].what.en().contains("BOM"));
    assert!(info.writes[1].what.en().contains("PATH aliases"));
    let net: Vec<_> = info.network.iter().map(|n| n.by.as_str()).collect();
    assert_eq!(net, ["codex"]);
    assert_eq!(info.plugins_fate, None);

    let applied = h.apply(&p).unwrap();
    let o = applied.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.name.as_deref(), Some("tools"));
    assert!(o.readd.is_none());
    assert!(applied.notes.is_empty(), "{:?}", applied.notes);
    let row = h.row("tools");
    assert_eq!(o.marketplace_id.as_deref(), Some(row.id.as_str()));
    assert_eq!(row.layer, MarketplaceLayer::User);
    assert!(row.removable);
    let recorded = h.entry("tools").unwrap();
    assert!(
        recorded["source"].as_str().unwrap().starts_with(r"\\?\"),
        "{recorded:?}"
    );
    let run = h.last_run();
    assert_eq!(
        normalize(Path::new(run["cwd"].as_str().unwrap())),
        normalize(&h.paths.run_dir())
    );
    assert_eq!(run["env"]["GIT_TERMINAL_PROMPT"], "0", "{run}");
    assert_eq!(run["env"]["DISABLE_TELEMETRY"], Value::Null);

    // The backup says what it was and is not restored.
    let backups = engine::list_backups(&h.paths);
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].status, "applied");
    assert_eq!(engine::backup_kind(&backups[0]), PlanKind::Market);
    assert!(engine::plan_restore(&h.paths, &backups[0].id).is_err());

    // The same folder again is registered already.
    let (_, en) = h.refused(&add(&path_text(&dir), None), "market_exists");
    assert!(en.contains("tools"), "{en}");
}

/// `owner/repo` and a ref: `--ref`, the clone and github.com; adding it a
/// second time is not a failure, nor an addition to undo.
#[test]
fn a_repository_is_cloned_and_added_once() {
    let h = home();
    h.write_config("# mine\r\nmodel_provider = \"x\"\r\n");
    let p = h.plan(&add("acme/tools", Some("v1")));
    let cmd = &p.commands[0];
    assert_eq!(
        cmd.args,
        [
            "plugin",
            "marketplace",
            "add",
            "acme/tools",
            "--ref",
            "v1",
            "--json"
        ]
    );
    assert_eq!(expect_of(cmd).name, None);
    assert_eq!(
        p.title.en(),
        "Add a marketplace (acme/tools) to Codex",
        "{}",
        p.title.ja()
    );
    let info = p.market.as_ref().unwrap();
    assert_eq!(info.name, None);
    assert_eq!(info.source.as_ref().unwrap().kind, MarketSourceKind::Github);
    assert_eq!(info.source.as_ref().unwrap().git_ref.as_deref(), Some("v1"));
    let writes: Vec<_> = info
        .writes
        .iter()
        .map(|w| (w.path.clone(), w.change))
        .collect();
    assert_eq!(
        writes,
        [
            (h.config(), WriteChange::Edit),
            (h.paths.codex_installed_marketplaces(), WriteChange::Create),
            (h.paths.codex_dir().join("tmp"), WriteChange::Create),
        ]
    );
    let net: Vec<_> = info
        .network
        .iter()
        .map(|n| (n.host.as_str(), n.by.as_str()))
        .collect();
    assert_eq!(net, [("github.com", "git")]);

    let o = h.apply(&p).unwrap().outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.name.as_deref(), Some("tools"));
    let entry = h.entry("tools").unwrap();
    assert_eq!(
        entry["source"].as_str(),
        Some("https://github.com/acme/tools.git")
    );
    assert_eq!(entry["ref"].as_str(), Some("v1"));
    // The copy of before is the file with its comment and CRLF.
    let backup = &engine::list_backups(&h.paths)[0];
    let kept = h.paths.backups_dir().join(&backup.id).join("k0.bin");
    assert_eq!(
        fs::read_to_string(kept).unwrap(),
        "# mine\r\nmodel_provider = \"x\"\r\n"
    );

    let again = h.plan(&add("acme/tools", Some("v1")));
    let o = h.apply(&again).unwrap().outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::AlreadyAdded);
    assert_eq!(o.name.as_deref(), Some("tools"));
}

/// `https` URLs go to the CLI as typed; Codex adds `.git` to a GitHub one.
#[test]
fn a_git_url_is_compared_as_codex_records_it() {
    let h = home();
    let p = h.plan(&add("https://git.example.com/team/kit.git", None));
    let info = p.market.as_ref().unwrap();
    assert_eq!(info.network[0].host, "git.example.com");
    assert_eq!(info.network[0].by, "git");
    assert_eq!(
        h.apply(&p).unwrap().outcome.unwrap().kind,
        OutcomeKind::Added
    );

    let url = "https://github.com/acme/gh-kit";
    let p = h.plan(&add(url, None));
    let before = h.config_text();
    let clone = h.git_market("gh-kit");
    let entry = |source: &str, extra: &str| {
        format!(
            "{before}\n[marketplaces.gh-kit]\nsource_type = 'git'\nsource = '{source}'\n{extra}"
        )
    };
    let answer =
        json!({"marketplaceName": "gh-kit", "installedRoot": clone, "alreadyAdded": false});
    // With `.git`, and a warning on stderr: not a failure.
    h.write_config(&entry(
        &format!("{url}.git"),
        "last_updated = '2026-01-01T00:00:00Z'\n",
    ));
    let v = h
        .check(&p, Some(&before), &answer, "WARNING: no PATH aliases\n")
        .unwrap();
    assert_eq!(v.outcome.unwrap().kind, OutcomeKind::Added);
    // Another repository, or a ref nobody asked for.
    for (source, extra) in [
        ("https://github.com/acme/other.git", ""),
        ("https://github.com/acme/gh-kit.git", "ref = 'dev'\n"),
    ] {
        h.write_config(&entry(source, extra));
        let e = h.check(&p, Some(&before), &answer, "").unwrap_err();
        assert_eq!(e.code(), "cli_unexpected", "{source} {extra}");
        both(&e);
    }
    // No manifest in the clone.
    h.write_config(&entry(&format!("{url}.git"), ""));
    fs::remove_dir_all(&clone).unwrap();
    let e = h.check(&p, Some(&before), &answer, "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    assert!(both(&e).1.contains("marketplace.json"), "{e}");
}

/// The folder Codex records (`\\?\C:\…`) is the one asked for; another one,
/// another name or another value changed is not.
#[test]
fn a_folder_s_record_is_compared_by_value() {
    let h = home();
    let dir = h.folder("tools");
    let p = h.plan(&add(&path_text(&dir), None));
    let verbatim = format!(r"\\?\{}", path_text(&dir));
    let table = |name: &str, source: &str| {
        format!("[marketplaces.{name}]\nsource_type = 'local'\nsource = '{source}'\n")
    };
    let answer =
        |name: &str| json!({"marketplaceName": name, "installedRoot": dir, "alreadyAdded": false});

    h.write_config(&table("tools", &verbatim));
    let v = h.check(&p, None, &answer("tools"), "").unwrap();
    assert_eq!(v.outcome.unwrap().kind, OutcomeKind::Added);
    // Registered before the run: never an addition to undo.
    let v = h
        .check(&p, Some(&table("tools", &verbatim)), &answer("tools"), "")
        .unwrap();
    assert_eq!(v.outcome.unwrap().kind, OutcomeKind::AlreadyAdded);

    h.write_config(&table("tools", &format!("{verbatim}-other")));
    let e = h.check(&p, None, &answer("tools"), "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");

    h.write_config(&table("renamed", &verbatim));
    let e = h.check(&p, None, &answer("renamed"), "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    assert!(both(&e).1.contains("renamed"), "{e}");

    // A name acm would not pass back to the CLI.
    let e = h.check(&p, None, &answer("../x"), "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");

    h.write_config(&format!("model = 'new'\n{}", table("tools", &verbatim)));
    let e = h.check(&p, None, &answer("tools"), "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    assert!(both(&e).1.contains("Other values"), "{e}");

    // A config that no longer parses.
    h.write_config("[marketplaces\n");
    let e = h.check(&p, None, &answer("tools"), "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    both(&e);
}

/// What the stand-in does wrong is a failure, and nothing is put back.
#[test]
fn an_addition_that_does_not_leave_what_was_asked_fails() {
    for (source, code, says) in [
        ("acme/noop-repo", "cli_failed", "not registered"),
        ("acme/extra-repo", "cli_unexpected", "Other values"),
        ("acme/oldjson-repo", "cli_unexpected", "codex"),
        (
            "acme/invalid-repo",
            "cli_failed",
            "invalid marketplace source",
        ),
    ] {
        let h = home();
        h.write_config("approval_policy = 'never'\n");
        let p = h.plan(&add(source, None));
        let (en, _) = h.failure(&p, code);
        assert!(en.contains(says), "{source}: {en}");
        assert!(!en.contains("gh auth login"), "{source}: {en}");
        assert_eq!(engine::list_backups(&h.paths)[0].status, "failed");
        // What the stand-in wrote stays.
        if source == "acme/extra-repo" {
            assert!(h.config_text().contains("changed-by-the-cli"));
        }
    }
    for source in ["acme/reorder-repo", "acme/flood-repo"] {
        let h = home();
        h.write_config("approval_policy = 'never'\n\n[tui]\nnotifications = true\n");
        let p = h.plan(&add(source, None));
        let o = h.apply(&p).unwrap().outcome.unwrap();
        assert_eq!(o.kind, OutcomeKind::Added, "{source}");
    }
}

/// The CLI's own words are masked, and a fetch that needs a sign-in says
/// how to sign in.
#[test]
fn a_refused_fetch_says_how_to_sign_in_without_the_secrets() {
    let h = home();
    let p = h.plan(&add("acme/perm-repo", None));
    let e = h.apply(&p).unwrap_err();
    assert_eq!(e.code(), "cli_failed", "{e}");
    let (ja, en) = both(&e);
    let WriteError::Cli { output, .. } = &e else {
        panic!("{e:?}");
    };
    let output = output.clone().unwrap();
    assert!(en.contains("Codex reported a failure"), "{en}");
    assert!(en.contains("Authentication failed"), "{en}");
    assert!(en.contains("gh auth login"), "{en}");
    assert!(output.contains("Error:"), "{output}");
    for s in [&ja, &en, &output] {
        assert!(!s.contains("SECRET") && !s.contains("u:p@"), "{s}");
    }
}

/// A stopped clone may leave Codex's staging folder and its lock.
#[test]
fn a_stopped_clone_says_what_may_be_left() {
    let h = home();
    let mut p = h.plan(&add("acme/hang-repo", None));
    p.commands[0].timeout = Some(Duration::from_secs(2));
    let (en, _) = h.failure(&p, "cli_timeout");
    assert!(en.contains(".staging.lock"), "{en}");
    assert!(en.contains("~/.codex/.tmp/marketplaces/.staging"), "{en}");
}

/// Refusals of an addition: the input check, a registered or reserved name,
/// a `config.toml` that cannot be read, and no `codex` on `PATH`.
#[test]
fn additions_acm_does_not_plan() {
    let h = home();
    h.refused(&add("file:///x", None), "market_source_invalid");
    h.refused(&add("git@example.com:o/r", None), "market_source_invalid");
    let dotted = h.folder("a.b");
    h.refused(&add(&path_text(&dotted), None), "market_name_invalid");
    let reserved = h.folder("openai-curated");
    h.refused(&add(&path_text(&reserved), None), "market_reserved");
    let dir = h.folder("tools");
    h.write_config("[marketplaces.Tools]\nsource_type = 'git'\nsource = 'https://h.example/t'\n");
    h.refused(&add(&path_text(&dir), None), "market_exists");
    h.write_config("[marketplaces\n");
    h.refused(&add("acme/tools", None), "parse");
    h.refused(&remove("0123456789abcdef"), "parse");
    fs::remove_file(h.config()).unwrap();

    fs::remove_file(h.stub.join("codex.cmd")).unwrap();
    let (ja, en) = h.refused(&add("acme/tools", None), "cli_not_found");
    assert!(ja.contains("codex が PATH にあれば"), "{ja}");
    assert!(en.contains("With codex on PATH"), "{en}");
    assert!(h.calls().is_empty());

    let e = h
        .try_plan(&MarketPlanRequest::List { harness: CODEX })
        .unwrap_err();
    assert_eq!(e.code(), "unsupported");
}

/// Nothing is started when the starting state changed after the plan.
#[test]
fn an_addition_planned_on_another_state_is_stale() {
    let h = home();
    let dir = h.folder("tools");
    let p = h.plan(&add(&path_text(&dir), None));
    h.write_config("[marketplaces.TOOLS]\nsource_type = 'git'\nsource = 'https://h.example/t'\n");
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    fs::remove_file(h.config()).unwrap();

    write(
        &dir.join(".agents/plugins/marketplace.json"),
        r#"{"name":"other","plugins":[]}"#,
    );
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    assert!(h.calls().is_empty());
    assert!(engine::list_backups(&h.paths).is_empty());
}

// ---- removing -----------------------------------------------------------------------

const GIT_CONFIG: &str = "\u{feff}# my settings\r\napproval_policy = 'never'\r\n\r\n\
[marketplaces.kit]\r\nsource_type = 'git'\r\nsource = 'https://github.com/acme/kit.git'\r\nref = 'v2'\r\n\r\n\
[marketplaces.other]\r\nsource_type = 'git'\r\nsource = 'https://h.example/other'\r\n\r\n\
[plugins.\"lint@kit\"]\r\nenabled = false\r\n\r\n\
[plugins.\"fmt@other\"]\r\nenabled = true\r\n";

fn kit_home() -> (Home, PathBuf) {
    let h = home();
    h.write_config(GIT_CONFIG);
    let clone = h.git_market("kit");
    write(
        &h.paths.codex_plugin_cache().join("kit/review/1.0.0/x.txt"),
        "x",
    );
    (h, clone)
}

/// A git marketplace: the registered name, the clone that goes, the plugins
/// that stay; the result offers to add it again.
#[test]
fn a_git_marketplace_is_removed_and_its_plugins_stay() {
    let (h, clone) = kit_home();
    let row = h.row("kit");
    let p = h.plan(&remove(&row.id));
    assert!(h.calls().is_empty());
    assert_eq!(
        p.title.en(),
        "Remove the marketplace “kit” from Codex",
        "{}",
        p.title.ja()
    );
    assert_eq!(p.kept, [h.config()]);
    let cmd = &p.commands[0];
    assert_eq!(
        cmd.args,
        ["plugin", "marketplace", "remove", "kit", "--json"]
    );
    assert_eq!(cmd.timeout, Some(Duration::from_secs(90)));
    assert_eq!(cmd.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert_eq!(cmd.asset_id, row.id);
    let m = expect_of(cmd);
    assert_eq!(m.gone, std::slice::from_ref(&clone));
    assert_eq!(m.fingerprint.len(), 64);
    assert!(!m.force);
    let keys: Vec<_> = m
        .dependents
        .iter()
        .map(|d| (d.key.as_str(), d.enabled, d.installed))
        .collect();
    assert_eq!(
        keys,
        [("lint@kit", Some(false), false), ("review@kit", None, true)]
    );

    let info = p.market.as_ref().unwrap();
    assert_eq!(info.plugins_fate, Some(PluginsFate::Kept));
    assert_eq!(info.plugins, m.dependents);
    let writes: Vec<_> = info
        .writes
        .iter()
        .map(|w| (w.path.clone(), w.change))
        .collect();
    assert_eq!(
        writes,
        [
            (h.config(), WriteChange::Edit),
            (clone.clone(), WriteChange::Delete),
            (h.paths.codex_dir().join("tmp"), WriteChange::Create),
        ]
    );
    let cautions = texts(&info.cautions);
    assert!(
        cautions.contains(&words::plan::codex_plugins_stay().en()),
        "{cautions:?}"
    );
    assert!(
        cautions
            .iter()
            .any(|c| c.contains("~/.codex/.tmp/marketplaces/kit")),
        "{cautions:?}"
    );
    assert!(!cautions.contains(&words::plan::codex_folder_stays().en()));
    assert_eq!(info.network[0].by, "codex");

    // The screen gets paths in the `~` form only.
    let view = serde_json::to_string(&display::view(&h.paths, &p)).unwrap();
    let temp = h.root.file_name().unwrap().to_string_lossy().into_owned();
    assert!(!view.contains(&temp), "{view}");
    // The approval is bound to the plugins listed.
    let mut other = p.commands.clone();
    let Expect::Market(m) = &mut other[0].expect else {
        panic!("not a marketplace's command");
    };
    m.dependents.pop();
    assert_ne!(
        engine::plan_digest_with(&p.id, &p.changes, &other, &p.dir_roots, &p.kept),
        p.digest
    );

    let applied = h.apply(&p).unwrap();
    let o = applied.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert_eq!(o.name.as_deref(), Some("kit"));
    assert_eq!(o.marketplace_id.as_deref(), Some(row.id.as_str()));
    let readd = o.readd.unwrap();
    assert_eq!(readd.harness(), CODEX);
    assert_eq!(readd.source(), "https://github.com/acme/kit.git");
    assert_eq!(readd.git_ref(), Some("v2"));
    assert!(!clone.exists());
    assert!(h.entry("kit").is_none());
    assert!(h.entry("other").is_some());
    assert!(h.config_text().contains("lint@kit"));
    assert!(h.paths.codex_plugin_cache().join("kit/review").is_dir());
    let Some(Subject::Market(s)) = &engine::list_backups(&h.paths)[0].subject else {
        panic!("no subject");
    };
    assert_eq!(s.readd.as_ref(), Some(&readd));
    assert!(s.removed.is_empty());

    // Adding it again passes the same checks.
    let again = h.plan(&add(readd.source(), readd.git_ref()));
    assert_eq!(
        h.apply(&again).unwrap().outcome.unwrap().kind,
        OutcomeKind::Added
    );
}

/// A folder: it stays, its emptied table goes, and it can be added again
/// from the path without `\\?\`.
#[test]
fn a_folder_marketplace_is_removed_and_the_folder_stays() {
    let h = home();
    let dir = h.folder("tools");
    h.write_config(&format!(
        "[marketplaces.tools]\nsource_type = 'local'\nsource = '\\\\?\\{}'\n",
        path_text(&dir)
    ));
    let p = h.removal("tools");
    let info = p.market.as_ref().unwrap();
    assert_eq!(
        texts(&info.cautions),
        [words::plan::codex_folder_stays().en()]
    );
    assert!(info.plugins.is_empty());
    assert_eq!(info.plugins_fate, None);
    assert!(expect_of(&p.commands[0]).gone.is_empty());

    let o = h.apply(&p).unwrap().outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert_eq!(o.readd.unwrap().source(), path_text(&dir));
    assert!(dir.join(".agents/plugins/marketplace.json").is_file());
    assert!(!h.config_text().contains("marketplaces"));
}

/// The default, the personal one, a name acm does not pass to the CLI, an
/// unknown row and no `codex`.
#[test]
fn removals_acm_does_not_plan() {
    let h = home();
    write(
        &h.paths
            .codex_curated()
            .join(".agents/plugins/marketplace.json"),
        r#"{"name":"openai-curated","plugins":[]}"#,
    );
    write(
        &h.paths.agents_personal_marketplace(),
        r#"{"name":"mine","plugins":[]}"#,
    );
    h.write_config(
        "[marketplaces.\"a.b\"]\nsource_type = 'git'\nsource = 'https://h.example/t'\n\n\
         [marketplaces.kit]\nsource_type = 'git'\nsource = 'https://h.example/kit'\n",
    );
    for name in ["openai-curated", "mine", "a.b"] {
        let (_, en) = h.refused(&remove(&h.row(name).id), "market_not_removable");
        assert!(!en.is_empty(), "{name}");
    }
    h.refused(&remove("0123456789abcdef"), "market_not_found");

    fs::remove_file(h.stub.join("codex.cmd")).unwrap();
    let (ja, _) = h.refused(&remove(&h.row("kit").id), "cli_not_found");
    assert!(
        ja.starts_with(words::reason::cli_missing_codex().as_sentence().ja()),
        "{ja}"
    );
    // The reasons of the rows stay their own without the CLI.
    h.refused(&remove(&h.row("mine").id), "market_not_removable");
    let mut rows = h.rows();
    catalogs::apply_cli_state(&mut rows, CODEX, acm_core::model::CliState::Missing);
    let kit = rows.iter().find(|r| r.name == "kit").unwrap();
    assert!(!kit.removable);
    assert_eq!(
        kit.manual.as_deref(),
        Some("codex plugin marketplace remove kit")
    );
    assert!(h.calls().is_empty());
}

/// The entry or its plugins changed after the plan: nothing is started.
#[test]
fn a_removal_planned_on_another_state_is_stale() {
    let (h, _) = kit_home();
    let p = h.removal("kit");
    for changed in [
        GIT_CONFIG.replace("ref = 'v2'", "ref = 'v3'"),
        GIT_CONFIG.replace("enabled = false", "enabled = true"),
        format!("{GIT_CONFIG}\r\n[plugins.\"new@kit\"]\r\nenabled = true\r\n"),
        GIT_CONFIG.replace("[marketplaces.kit]", "[marketplaces.Kit]"),
    ] {
        h.write_config(&changed);
        assert_eq!(h.apply(&p).unwrap_err().code(), "stale", "{changed}");
    }
    h.write_config(GIT_CONFIG);
    let cache = h.paths.codex_plugin_cache().join("kit/more/1.0.0");
    fs::create_dir_all(&cache).unwrap();
    assert_eq!(h.apply(&p).unwrap_err().code(), "stale");
    assert!(h.calls().is_empty());
    assert!(engine::list_backups(&h.paths).is_empty());

    // An unrelated value changed: the removal is still the one planned.
    fs::remove_dir_all(h.paths.codex_plugin_cache().join("kit/more")).unwrap();
    h.write_config(&GIT_CONFIG.replace("'never'", "'on-request'"));
    assert!(h.apply(&p).is_ok());
}

/// What a removal must leave: the entry and the clone gone, the rest as it
/// was.
#[test]
fn a_removal_that_does_not_leave_what_was_expected_fails() {
    for (name, code, says) in [
        ("noop-kit", "cli_failed", "still has"),
        ("extra-kit", "cli_unexpected", "Other values"),
        ("oldjson-kit", "cli_unexpected", "codex"),
        ("notconf-kit", "cli_failed", "not configured"),
    ] {
        let h = home();
        h.write_config(&format!(
            "[marketplaces.{name}]\nsource_type = 'git'\nsource = 'https://h.example/{name}'\n"
        ));
        h.git_market(name);
        let p = h.removal(name);
        let (en, _) = h.failure(&p, code);
        assert!(en.contains(says), "{name}: {en}");
        assert!(!en.contains("gh auth login"), "{name}: {en}");
    }

    let (h, clone) = kit_home();
    let p = h.removal("kit");
    let without = GIT_CONFIG.replace(
        "[marketplaces.kit]\r\nsource_type = 'git'\r\nsource = 'https://github.com/acme/kit.git'\r\nref = 'v2'\r\n\r\n",
        "",
    );
    assert_ne!(without, GIT_CONFIG);
    h.write_config(&without);
    let answer = json!({"marketplaceName": "kit", "installedRoot": null});
    // The clone is still there.
    let e = h.check(&p, Some(GIT_CONFIG), &answer, "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    assert!(both(&e).1.contains("was not deleted"), "{e}");
    fs::remove_dir_all(clone).unwrap();
    let v = h.check(&p, Some(GIT_CONFIG), &answer, "").unwrap();
    assert_eq!(v.outcome.unwrap().kind, OutcomeKind::Removed);
    // The answer names another marketplace.
    let other = json!({"marketplaceName": "other", "installedRoot": null});
    let e = h.check(&p, Some(GIT_CONFIG), &other, "").unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
}

/// A name the personal marketplace has: removing the added one would not
/// leave things as they were, so no undo is offered.
#[test]
fn an_addition_of_a_name_that_was_there_gets_no_id() {
    let h = home();
    write(
        &h.paths.agents_personal_marketplace(),
        r#"{"name":"Tools","plugins":[]}"#,
    );
    let dir = h.folder("tools");
    let o = h
        .apply(&h.plan(&add(&path_text(&dir), None)))
        .unwrap()
        .outcome
        .unwrap();
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.marketplace_id, None);
}

#[test]
fn a_removal_acm_cannot_reverse_says_so() {
    let h = home();
    h.write_config(
        "[marketplaces.old]\nsource_type = 'git'\nsource = 'git@example.com:o/old.git'\n",
    );
    h.git_market("old");
    let plan = h.removal("old");
    let said = plan.market.as_ref().unwrap().no_readd.clone().unwrap();
    assert!(said.en().contains("config.toml"), "{}", said.en());
}
