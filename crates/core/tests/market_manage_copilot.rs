//! Copilot's marketplaces (stage M, unit MP): the plans of an addition, a
//! removal and the list, the checks before and after the commands, and what
//! Copilot may clear, in a fake home with the stand-in `copilot` of
//! `cli_stub` only. Nothing here touches the real profile or starts a real
//! CLI.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use acm_core::cli::RunOutput;
use acm_core::market::catalogs::{CopilotListed, row_id};
use acm_core::market::manage::{
    self, MarketAction, MarketBefore, MarketPlanRequest, MarketRole, PluginsFate, Readd,
    WriteChange, copilot,
};
use acm_core::model::HarnessId;
use acm_core::paths::Paths;
use acm_core::text::{Describe, Text};
use acm_core::update::OutcomeKind;
use acm_core::write::engine::{self, Applied, Expect, Hooks, Plan, Snap, WriteError};
use acm_core::write::subject::Subject;
use serde_json::{Value, json};

const ADD: [&str; 3] = ["plugin", "marketplace", "add"];
const LIST: [&str; 4] = ["plugin", "marketplace", "list", "--json"];
const PLUGIN_LIST: [&str; 3] = ["plugin", "list", "--json"];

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

impl Home {
    fn set(&self, settings: Value) {
        write(&self.paths.copilot_settings(), &settings.to_string());
    }

    fn settings(&self) -> Value {
        let text = fs::read_to_string(self.paths.copilot_settings()).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// A folder marketplace `name` of Copilot's form.
    fn folder(&self, name: &str) -> String {
        let dir = self.root.join("sources").join(name);
        write(
            &dir.join(".github/plugin/marketplace.json"),
            &format!(r#"{{"name":"{name}","owner":{{"name":"x"}},"plugins":[]}}"#),
        );
        dir.to_string_lossy().into_owned()
    }

    /// A copy of the plugin `plugin` of `market` under `installed-plugins`.
    fn install(&self, market: &str, plugin: &str) -> PathBuf {
        let dir = self.paths.copilot_installed_plugins().join(market);
        let dir = dir.join(plugin);
        write(
            &dir.join("plugin.json"),
            &format!(r#"{{"name":"{plugin}","version":"1.0.0"}}"#),
        );
        dir
    }

    /// The commands the stand-in was started with, without its name.
    fn calls(&self) -> Vec<Vec<String>> {
        let log = self.stub.join("node_modules/stub/calls.log");
        let text = fs::read_to_string(log).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str::<Vec<String>>(l).unwrap()[1..].to_vec())
            .collect()
    }

    fn runs(&self) -> Vec<Value> {
        let log = self.stub.join("node_modules/stub/runs.log");
        let text = fs::read_to_string(log).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn plan(
        &self,
        req: MarketPlanRequest,
        held: Option<&[CopilotListed]>,
    ) -> Result<Plan, WriteError> {
        let scan = acm_core::scan::scan(&self.paths);
        manage::plan(&self.paths, &scan, &req, held)
    }

    fn add_plan(&self, source: &str) -> Plan {
        self.plan(add(source), None).unwrap()
    }

    fn remove_plan(&self, name: &str, held: Option<&[CopilotListed]>) -> Plan {
        self.plan(remove(name), held).unwrap()
    }

    fn list_plan(&self) -> Plan {
        let req = MarketPlanRequest::List {
            harness: HarnessId::Copilot,
        };
        self.plan(req, None).unwrap()
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, plan, &Hooks::default())
    }

    fn ok(&self, plan: &Plan) -> Applied {
        self.apply(plan).unwrap_or_else(|e| panic!("{e}"))
    }

    fn fail(&self, plan: &Plan, code: &str) -> WriteError {
        let e = self.apply(plan).expect_err("should fail");
        assert_eq!(e.code(), code, "{e}");
        e
    }

    /// Asks for the list and takes its answer.
    fn ask(&self) -> Vec<CopilotListed> {
        self.ok(&self.list_plan());
        let answer = copilot::take_answer(&self.paths).expect("an answer");
        answer.result.unwrap_or_else(|e| panic!("{e:?}"))
    }
}

fn add(source: &str) -> MarketPlanRequest {
    MarketPlanRequest::Add {
        harness: HarnessId::Copilot,
        source: source.into(),
        git_ref: None,
    }
}

fn remove(name: &str) -> MarketPlanRequest {
    MarketPlanRequest::Remove {
        harness: HarnessId::Copilot,
        marketplace_id: row_id(HarnessId::Copilot, name),
    }
}

fn github(repo: &str) -> Value {
    json!({"source": {"source": "github", "repo": repo}})
}

fn directory(path: &str) -> Value {
    json!({"source": {"source": "directory", "path": path}})
}

fn args(plan: &Plan) -> Vec<Vec<String>> {
    plan.commands.iter().map(|c| c.args.clone()).collect()
}

fn roles(plan: &Plan) -> Vec<MarketRole> {
    plan.commands
        .iter()
        .map(|c| match &c.expect {
            Expect::Market(m) => m.role,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn timeouts(plan: &Plan) -> Vec<u64> {
    plan.commands
        .iter()
        .map(|c| c.timeout.unwrap().as_secs())
        .collect()
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// Both languages are there, and the English one has no Japanese.
fn bilingual(t: &Text) {
    assert!(!t.ja().is_empty() && !t.en().is_empty(), "{t:?}");
    let japanese = |c: char| matches!(c, '\u{3000}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}');
    assert!(!t.en().chars().any(japanese), "{}", t.en());
}

fn said(notes: &[Text]) -> String {
    notes.iter().for_each(bilingual);
    notes.iter().map(Text::en).collect::<Vec<_>>().join("\n")
}

fn message(e: &WriteError) -> String {
    let problem = e.problem();
    problem.lines.iter().for_each(bilingual);
    problem
        .lines
        .iter()
        .map(Text::en)
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- the plans ------------------------------------------------------------------------

#[test]
fn an_addition_is_planned_from_the_files_only() {
    let h = home();
    let tools = h.folder("tools");
    let here = h.folder("local-dev");
    // Comments, as Copilot writes none and a person may.
    write(
        &h.paths.copilot_settings(),
        &format!(
            "// mine\n{{\"extraKnownMarketplaces\":{{\"local-dev\":{}}},\n\
             \"enabledPlugins\":{{\"helper@local-dev\":true,\"x@elsewhere\":true}},}}",
            directory(&here)
        ),
    );
    let helper = h.install("local-dev", "helper");
    h.install("elsewhere", "x");

    let plan = h.add_plan(&tools);
    assert_eq!(
        args(&plan),
        [strings(&[ADD[0], ADD[1], ADD[2], &tools]), strings(&LIST)]
    );
    assert_eq!(roles(&plan), [MarketRole::Run, MarketRole::Check]);
    assert_eq!(timeouts(&plan), [180, 45]);
    for c in &plan.commands {
        assert_eq!(c.harness, Some(HarnessId::Copilot));
        assert_eq!(c.program, "copilot");
        assert_eq!(c.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    }
    assert!(plan.changes.is_empty());
    assert_eq!(plan.kept, [h.paths.copilot_settings()]);

    let info = plan.market.as_ref().unwrap();
    assert_eq!(info.action, MarketAction::Add);
    assert_eq!(info.name.as_deref(), Some("tools"));
    let writes: Vec<_> = info.writes.iter().map(|w| w.path.clone()).collect();
    assert_eq!(
        writes,
        [h.paths.copilot_settings(), h.paths.copilot_config()]
    );
    assert_eq!(info.writes[0].change, WriteChange::Edit);
    info.writes.iter().for_each(|w| bilingual(&w.what));
    // Nothing of a folder is cloned.
    let by: Vec<_> = info.network.iter().map(|n| n.by.as_str()).collect();
    assert_eq!(by, ["gh", "copilot"]);
    assert!(info.cautions.is_empty());
    assert_eq!(info.cleanup, [helper], "only the folder marketplace's");
    // The settings entries that may be taken out are listed too.
    assert_eq!(info.cleanup_entries, ["helper@local-dev"]);
    assert_eq!(info.comments_lost, [h.paths.copilot_settings()]);
    assert!(h.calls().is_empty(), "planning starts nothing");
}

#[test]
fn a_remote_addition_says_what_it_clones() {
    let h = home();
    let plan = h.add_plan("acme/tools");
    assert_eq!(
        args(&plan)[0],
        strings(&["plugin", "marketplace", "add", "acme/tools"])
    );
    let info = plan.market.as_ref().unwrap();
    assert_eq!(info.name, None);
    assert_eq!(info.writes[0].change, WriteChange::Create);
    assert!(
        info.writes
            .iter()
            .any(|w| w.path == h.paths.copilot_marketplaces() && w.change == WriteChange::Create)
    );
    let net: Vec<_> = info
        .network
        .iter()
        .map(|n| (n.host.as_str(), n.by.as_str()))
        .collect();
    assert_eq!(
        net,
        [
            ("github.com", "gh"),
            ("github.com", "git"),
            ("api.github.com", "copilot")
        ]
    );
    assert_eq!(info.cautions.len(), 1);
    info.cautions.iter().for_each(bilingual);
    assert!(info.cleanup.is_empty() && info.comments_lost.is_empty());

    let plan = h.add_plan("https://example.com/acme/market.git");
    let info = plan.market.as_ref().unwrap();
    assert_eq!(info.network[1].host, "example.com");
    assert!(h.calls().is_empty());
}

#[test]
fn what_cannot_be_added_makes_no_plan() {
    let h = home();
    let tools = h.folder("tools");
    h.set(json!({"extraKnownMarketplaces": {"Tools": github("a/b")}}));
    let code = |source: &str| h.plan(add(source), None).unwrap_err().code();
    assert_eq!(code("file:///x"), "market_source_invalid");
    assert_eq!(code(&tools), "market_exists");
    // A name only Copilot's own list has.
    let other = h.folder("kept-elsewhere");
    let held = [CopilotListed {
        name: "kept-elsewhere".into(),
        source: "GitHub: a/b".into(),
        is_default: false,
    }];
    let e = h.plan(add(&other), Some(&held)).unwrap_err();
    assert_eq!(e.code(), "market_exists");

    write(&h.paths.copilot_settings(), "not json");
    assert_eq!(code("acme/tools"), "parse");

    // No copilot on PATH.
    let none = Home {
        paths: Paths::from_home(&h.root).with_cli_path(cli_stub::node_dir().into_os_string()),
        ..h
    };
    let e = none.plan(add("acme/tools"), None).unwrap_err();
    assert_eq!(e.code(), "cli_not_found");
    assert!(none.calls().is_empty());
}

// ---- additions ---------------------------------------------------------------------------

#[test]
fn a_folder_is_added_and_checked_by_value() {
    let h = home();
    let tools = h.folder("tools");
    write(
        &h.paths.copilot_settings(),
        "{\n  // mine\n  \"theme\": \"dark\"\n}\n",
    );
    let done = h.ok(&h.add_plan(&tools));
    let o = done.outcome.clone().expect("an outcome");
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.name.as_deref(), Some("tools"));
    assert_eq!(
        o.marketplace_id,
        Some(row_id(HarnessId::Copilot, "tools")),
        "there was no row of the name: it can be undone"
    );
    // The comment is gone: where the original is.
    let kept_note = said(&done.notes);
    assert_eq!(done.notes.len(), 1, "{kept_note}");
    assert!(kept_note.contains("settings.json"), "{kept_note}");
    assert!(
        kept_note.contains(&done.backup_dir.file_name().unwrap().to_string_lossy()[..]),
        "{kept_note}"
    );
    assert_eq!(h.settings()["theme"], "dark");
    // The file shows the addition: the check after it is not run (P1-4).
    assert_eq!(h.calls(), [strings(&[ADD[0], ADD[1], ADD[2], &tools])]);
    let run = &h.runs()[0];
    let cwd = PathBuf::from(run["cwd"].as_str().unwrap());
    assert_eq!(cwd.file_name(), h.paths.run_dir().file_name());
    assert_eq!(run["env"]["GCM_INTERACTIVE"], "never");
    // The original, with its comment, is kept.
    let kept = fs::read_to_string(done.backup_dir.join("manifest.json")).unwrap();
    assert!(kept.contains("settings.json"), "{kept}");
}

#[test]
fn a_remote_addition_is_read_from_the_settings() {
    let h = home();
    for source in [
        "acme/tools",
        "https://example.com/acme/market.git",
        // Keys in another order are the same values.
        "acme/reorder-tools",
        // An old answer to the check does not undo what the files show.
        "acme/oldjson-tools",
    ] {
        let done = h.ok(&h.add_plan(source));
        let o = done.outcome.clone().expect("an outcome");
        assert_eq!(o.kind, OutcomeKind::Added, "{source}");
        assert!(o.marketplace_id.is_some(), "{source}");
    }
    // Again: Copilot refuses it.
    let e = h.fail(&h.add_plan("acme/tools"), "cli_failed");
    let WriteError::Cli { output, .. } = &e else {
        panic!("{e}");
    };
    assert!(output.as_deref().unwrap().contains("already added"), "{e}");
}

#[test]
fn an_addition_recorded_in_config_only_is_confirmed_by_the_list() {
    let h = home();
    let done = h.ok(&h.add_plan("acme/team-tools"));
    let o = done.outcome.clone().expect("an outcome");
    assert_eq!(o.kind, OutcomeKind::Added);
    assert_eq!(o.name.as_deref(), Some("team-tools"));
    assert_eq!(o.marketplace_id, None, "no row of the files to remove");
    assert!(said(&done.notes).contains("config.json"), "{done:?}");
    // Nothing in `settings.json`: Copilot's list is asked.
    assert_eq!(h.calls().len(), 2);
}

#[test]
fn an_addition_that_left_something_else_fails() {
    let h = home();
    let e = h.fail(&h.add_plan("acme/noop-tools"), "cli_failed");
    assert!(message(&e).contains("not registered"), "{e}");
    let e = h.fail(&h.add_plan("acme/extra-tools"), "cli_unexpected");
    message(&e);
    assert_eq!(h.settings()["model"], "changed-by-the-cli");

    let h = home();
    let e = h.fail(&h.add_plan("acme/invalid-tools"), "cli_failed");
    assert!(message(&e).contains("gh auth login"), "{e}");
    assert_eq!(h.calls().len(), 1, "no check after a failure");

    let e = h.fail(&h.add_plan("acme/perm-tools"), "cli_failed");
    let WriteError::Cli { output, .. } = &e else {
        panic!("{e}");
    };
    let output = output.as_deref().unwrap();
    assert!(output.contains("h.example"), "{output}");
    assert!(
        !output.contains("SECRET") && !output.contains("u:p"),
        "{output}"
    );
}

#[test]
fn a_clone_stopped_partway_says_what_may_be_left() {
    let h = home();
    let mut plan = h.add_plan("acme/hang-tools");
    plan.commands[0].timeout = Some(Duration::from_secs(2));
    let e = h.apply(&plan).unwrap_err();
    let text = message(&e);
    assert!(
        text.contains(".copilot-clone-*") && text.contains(".lock"),
        "{text}"
    );
}

/// The check of the addition's command, with settings written here (the
/// stand-in adds one entry only).
fn verify_added(
    h: &Home,
    plan: &Plan,
    before: &Value,
    after: &Value,
) -> Result<manage::Verified, WriteError> {
    let cmd = &plan.commands[0];
    let Expect::Market(m) = &cmd.expect else {
        panic!();
    };
    let file = h.paths.copilot_settings();
    h.set(after.clone());
    let before = MarketBefore {
        files: vec![(file, Snap::File(before.to_string().into_bytes()))],
    };
    let out = RunOutput {
        code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
        truncated: false,
    };
    copilot::verify(&h.paths, cmd, m, &out, &before)
}

#[test]
fn several_new_entries_are_told_apart_by_their_source() {
    let h = home();
    let plan = h.add_plan("acme/tools");
    let before = json!({"theme": "dark"});
    let with = |markets: Value| json!({"theme": "dark", "extraKnownMarketplaces": markets});

    // A one-time migration beside the one asked for.
    let after = with(json!({"copilot-plugins": github("x/y"), "tools": github("Acme/Tools")}));
    let v = verify_added(&h, &plan, &before, &after).unwrap();
    assert_eq!(v.outcome.unwrap().name.as_deref(), Some("tools"));
    assert!(said(&v.notes).contains("copilot-plugins"));

    let after = with(json!({"one": github("acme/tools"), "two": github("acme/tools")}));
    let e = verify_added(&h, &plan, &before, &after).unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    message(&e);

    let after = with(json!({"tools": github("acme/other")}));
    let e = verify_added(&h, &plan, &before, &after).unwrap_err();
    assert_eq!(e.code(), "cli_unexpected");
    message(&e);

    // Nothing new and the source there already: not offered for undoing.
    let there = with(json!({"tools": github("acme/tools")}));
    let v = verify_added(&h, &plan, &there, &there).unwrap();
    let o = v.outcome.unwrap();
    assert_eq!(o.kind, OutcomeKind::AlreadyAdded);
    assert_eq!(o.marketplace_id, None);

    // A folder whose entry got another name than its manifest's.
    let folder = h.folder("named");
    h.set(before.clone());
    let plan = h.add_plan(&folder);
    let after = with(json!({"renamed": directory(&folder)}));
    let e = verify_added(&h, &plan, &before, &after).unwrap_err();
    assert!(message(&e).contains("renamed"), "{e}");
}

#[test]
fn a_folder_that_changed_after_the_plan_is_stale() {
    let h = home();
    let tools = h.folder("tools");
    let plan = h.add_plan(&tools);
    let manifest = Path::new(&tools).join(".github/plugin/marketplace.json");
    write(&manifest, r#"{"name":"other","plugins":[]}"#);
    h.fail(&plan, "stale");

    h.folder("tools");
    let plan = h.add_plan(&tools);
    h.set(json!({"extraKnownMarketplaces": {"tools": github("a/b")}}));
    h.fail(&plan, "stale");
    assert!(h.calls().is_empty());
}

// ---- removals ------------------------------------------------------------------------------

#[test]
fn a_marketplace_without_plugins_is_removed() {
    let h = home();
    h.ok(&h.add_plan("acme/tools"));
    let before = h.calls().len();
    let mut settings = h.settings();
    // A switch left off: shown, but nothing to force.
    settings["enabledPlugins"] = json!({"gone@tools": false, "x@elsewhere": true});
    h.set(settings);

    let plan = h.remove_plan("tools", None);
    assert_eq!(
        args(&plan),
        [strings(&["plugin", "marketplace", "remove", "tools"])]
    );
    assert_eq!(timeouts(&plan), [90]);
    let info = plan.market.as_ref().unwrap();
    assert!(!info.force);
    assert_eq!(info.plugins.len(), 1);
    assert_eq!(info.plugins[0].key, "gone@tools");
    assert!(!info.plugins[0].installed);
    assert_eq!(info.plugins_fate, Some(PluginsFate::Uninstalled));
    let clone: Vec<_> = info
        .writes
        .iter()
        .filter(|w| w.change == WriteChange::Delete)
        .collect();
    assert_eq!(clone.len(), 1, "{:?}", info.writes);
    let clone = clone[0].path.clone();
    assert!(clone.is_dir());

    let done = h.ok(&plan);
    let o = done.outcome.clone().unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert_eq!(o.marketplace_id, Some(row_id(HarnessId::Copilot, "tools")));
    assert_eq!(
        o.readd.as_ref().map(Readd::source),
        Some("acme/tools"),
        "{o:?}"
    );
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert!(!clone.exists());
    assert_eq!(h.settings()["enabledPlugins"], json!({"x@elsewhere": true}));
    assert_eq!(h.calls().len(), before + 1);
}

#[test]
fn a_removal_with_plugins_checks_copilots_list_first() {
    let h = home();
    h.set(json!({
        "extraKnownMarketplaces": {"tools": github("acme/tools"), "other": github("a/b")},
        "enabledPlugins": {"alpha@tools": true, "beta@tools": false, "x@other": true},
    }));
    let copy = h.install("tools", "alpha");
    let plan = h.remove_plan("tools", None);
    assert_eq!(
        args(&plan),
        [
            strings(&PLUGIN_LIST),
            strings(&["plugin", "marketplace", "remove", "--force", "tools"]),
        ]
    );
    assert_eq!(roles(&plan), [MarketRole::Check, MarketRole::Run]);
    assert_eq!(timeouts(&plan), [45, 90]);
    let info = plan.market.as_ref().unwrap();
    assert!(info.force);
    let installed: Vec<_> = info
        .plugins
        .iter()
        .map(|p| (p.key.as_str(), p.installed, p.enabled))
        .collect();
    assert_eq!(
        installed,
        [
            ("alpha@tools", true, Some(true)),
            ("beta@tools", false, Some(false))
        ]
    );
    assert!(
        info.writes
            .iter()
            .any(|w| w.change == WriteChange::Delete && w.path == copy.parent().unwrap())
    );
    assert_eq!(info.cautions.len(), 1);
    info.cautions.iter().for_each(bilingual);
    let Some(Subject::Market(s)) = &plan.subject else {
        panic!();
    };
    assert!(s.force);
    assert_eq!(s.removed, ["alpha@tools"]);

    let done = h.ok(&plan);
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    assert!(!copy.exists());
    assert_eq!(h.settings()["enabledPlugins"], json!({"x@other": true}));
    assert_eq!(h.calls().len(), 2);
}

#[test]
fn a_removal_is_stale_once_the_row_or_its_plugins_changed() {
    let h = home();
    h.set(json!({"extraKnownMarketplaces": {"tools": github("acme/tools")}}));
    h.install("tools", "alpha");
    let plan = h.remove_plan("tools", None);
    h.install("tools", "beta");
    h.fail(&plan, "stale");

    let plan = h.remove_plan("tools", None);
    h.set(json!({"extraKnownMarketplaces": {"tools": github("acme/moved")}}));
    h.fail(&plan, "stale");

    let plan = h.remove_plan("tools", None);
    h.set(json!({}));
    h.fail(&plan, "stale");
    assert!(h.calls().is_empty());
}

#[test]
fn the_removal_does_not_run_when_copilot_counts_other_plugins() {
    let h = home();
    // A Copilot that clears on any command: the check before the removal
    // takes away what the confirmation listed.
    let here = h.folder("cleanup-dev");
    h.set(json!({
        "extraKnownMarketplaces": {"cleanup-dev": directory(&here)},
        "enabledPlugins": {"alpha@cleanup-dev": true},
    }));
    h.install("cleanup-dev", "alpha");
    let plan = h.remove_plan("cleanup-dev", None);
    let info = plan.market.as_ref().unwrap();
    assert!(info.force);
    info.cautions.iter().for_each(bilingual);
    assert_eq!(info.cautions.len(), 2, "config.json and the folder stays");

    let e = h.fail(&plan, "stale");
    let text = message(&e);
    assert!(
        text.contains("cleanup-dev/alpha"),
        "what was cleared: {text}"
    );
    assert_eq!(h.calls(), [strings(&PLUGIN_LIST)], "no removal");
    assert!(h.settings()["extraKnownMarketplaces"]["cleanup-dev"].is_object());
}

#[test]
fn a_refusal_for_plugins_is_not_forced() {
    let h = home();
    h.set(json!({"extraKnownMarketplaces": {"deps-tools": github("acme/deps-tools")}}));
    let plan = h.remove_plan("deps-tools", None);
    let e = h.fail(&plan, "market_has_plugins");
    // The names are listed apart from the sentence, once.
    assert!(!message(&e).contains("alpha"), "{e}");
    let WriteError::HasPlugins {
        refused, output, ..
    } = &e
    else {
        panic!("{e}");
    };
    let (plugins, manual) = (&refused.plugins, &refused.manual);
    assert_eq!(plugins, &["alpha", "beta"]);
    assert_eq!(
        manual,
        "copilot plugin marketplace remove --force deps-tools"
    );
    assert_eq!(
        copilot::plugins_in_refusal(output.as_deref().unwrap()),
        ["alpha", "beta"]
    );
    assert_eq!(h.calls().len(), 1);
}

#[test]
fn a_removal_that_left_something_else_fails() {
    let h = home();
    for (name, code) in [
        ("noop-tools", "cli_unexpected"),
        ("extra-tools", "cli_unexpected"),
        ("notconf-tools", "cli_failed"),
    ] {
        h.set(json!({"extraKnownMarketplaces": {name: github("acme/tools")}}));
        let e = h.fail(&h.remove_plan(name, None), code);
        message(&e);
    }
}

#[test]
fn rows_acm_does_not_remove_make_no_plan() {
    let h = home();
    let code = |name: &str| h.plan(remove(name), None).unwrap_err().code();
    assert_eq!(code("nothing-here"), "market_not_found");
    assert_eq!(code("awesome-copilot"), "market_not_removable");
    assert!(h.calls().is_empty());
}

#[test]
fn a_row_only_copilots_list_has_is_removed_and_checked_against_the_list() {
    let h = home();
    h.ok(&h.add_plan("acme/team-tools"));
    // Without a list, there is no row.
    let e = h.plan(remove("team-tools"), None).unwrap_err();
    assert_eq!(e.code(), "market_not_found");

    let held = h.ask();
    assert!(held.iter().any(|l| l.name == "team-tools"), "{held:?}");
    let plan = h.remove_plan("team-tools", Some(&held));
    assert_eq!(
        args(&plan),
        [
            strings(&["plugin", "marketplace", "remove", "team-tools"]),
            strings(&LIST),
        ]
    );
    assert_eq!(roles(&plan), [MarketRole::Run, MarketRole::Check]);
    let info = plan.market.as_ref().unwrap();
    let writes: Vec<_> = info.writes.iter().map(|w| w.path.clone()).collect();
    assert_eq!(writes, [h.paths.copilot_config()]);

    // The plan holds the list's names: it needs no list any more.
    let done = h.ok(&plan);
    let o = done.outcome.clone().unwrap();
    assert_eq!(o.kind, OutcomeKind::Removed);
    assert_eq!(
        o.marketplace_id,
        Some(row_id(HarnessId::Copilot, "team-tools"))
    );
    assert!(!h.ask().iter().any(|l| l.name == "team-tools"));
}

#[test]
fn a_listed_row_still_listed_or_with_a_conflict_is_refused() {
    let h = home();
    write(
        &h.paths.copilot_config(),
        &json!({"marketplaces": {"noop-team": {"source": "github", "repo": "a/b"}}}).to_string(),
    );
    let held = h.ask();
    let plan = h.remove_plan("noop-team", Some(&held));
    let e = h.fail(&plan, "cli_failed");
    assert!(message(&e).contains("noop-team"), "{e}");

    // Installed plugins: never forced for a row of the list only.
    h.set(json!({"enabledPlugins": {"alpha@noop-team": true}}));
    let e = h.plan(remove("noop-team"), Some(&held)).unwrap_err();
    assert_eq!(e.code(), "market_not_removable");

    // Claude Code has a marketplace of the name.
    h.set(json!({}));
    let plan = h.remove_plan("noop-team", Some(&held));
    write(
        &h.paths.claude_settings(),
        &json!({"extraKnownMarketplaces": {"Noop-Team": github("a/b")}}).to_string(),
    );
    h.fail(&plan, "stale");
    let e = h.plan(remove("noop-team"), Some(&held)).unwrap_err();
    assert_eq!(e.code(), "market_not_removable");
}

// ---- the list ----------------------------------------------------------------------------

#[test]
fn the_list_is_asked_by_a_plan_and_its_answer_taken_once() {
    let h = home();
    let here = h.folder("local-dev");
    h.set(json!({"extraKnownMarketplaces": {
        "local-dev": directory(&here),
        "perm-tools": github("acme/tools"),
    }}));
    let plan = h.list_plan();
    assert_eq!(args(&plan), [strings(&LIST)]);
    assert_eq!(timeouts(&plan), [45]);
    assert_eq!(plan.kept, [h.paths.copilot_settings()]);
    let info = plan.market.as_ref().unwrap();
    assert_eq!(info.action, MarketAction::List);
    assert_eq!(info.name, None);
    assert_eq!(info.writes.len(), 1);
    assert!(h.calls().is_empty());
    assert_eq!(copilot::take_answer(&h.paths), None);

    let done = h.ok(&plan);
    let o = done.outcome.clone().unwrap();
    assert_eq!(o.kind, OutcomeKind::Listed);
    assert_eq!(o.name, None);
    let answer = copilot::take_answer(&h.paths).unwrap();
    assert_eq!(copilot::take_answer(&h.paths), None, "once");
    assert!(answer.info().ok && answer.info().problem.is_none());
    assert!(answer.ran_at.ends_with('Z'), "{}", answer.ran_at);
    let list = answer.result.unwrap();
    let find = |name: &str| list.iter().find(|l| l.name == name).unwrap();
    assert!(find("awesome-copilot").is_default);
    let source = &find("perm-tools").source;
    assert!(source.starts_with("URL: https://"), "{source}");
    assert!(
        !source.contains("SECRET") && !source.contains("u:p"),
        "{source}"
    );
    let local = &find("local-dev").source;
    assert!(local.starts_with("Local: ~"), "{local}");
}

#[test]
fn a_list_that_fails_says_why() {
    // An old Copilot answers in words.
    let h = home();
    h.set(json!({"extraKnownMarketplaces": {"oldjson-tools": github("acme/tools")}}));
    let e = h.fail(&h.list_plan(), "cli_unexpected");
    assert!(message(&e).contains("1.0.85"), "{e}");
    let answer = copilot::take_answer(&h.paths).unwrap();
    assert!(!answer.info().ok);
    let problem = answer.info().problem.unwrap();
    bilingual(&problem);
    assert!(problem.en().contains("1.0.85"), "{}", problem.en());

    // One that never ends.
    h.set(json!({"extraKnownMarketplaces": {"hang-tools": github("acme/tools")}}));
    let mut plan = h.list_plan();
    plan.commands[0].timeout = Some(Duration::from_secs(2));
    assert!(h.apply(&plan).is_err());
    let answer = copilot::take_answer(&h.paths).unwrap();
    bilingual(answer.result.as_ref().unwrap_err());
}

#[test]
fn what_copilot_clears_is_a_caution() {
    let h = home();
    let here = h.folder("cleanup-dev");
    h.set(json!({
        "extraKnownMarketplaces": {"cleanup-dev": directory(&here)},
        "enabledPlugins": {"alpha@cleanup-dev": true, "x@elsewhere": true},
    }));
    let copy = h.install("cleanup-dev", "alpha");
    let plan = h.list_plan();
    assert_eq!(
        plan.market.as_ref().unwrap().cleanup,
        std::slice::from_ref(&copy)
    );
    assert_eq!(
        plan.market.as_ref().unwrap().cleanup_entries,
        ["alpha@cleanup-dev"]
    );
    let done = h.ok(&plan);
    assert!(!copy.exists());
    let notes = said(&done.notes);
    assert!(notes.contains("cleanup-dev/alpha"), "{notes}");
    assert!(notes.contains("alpha@cleanup-dev"), "{notes}");
}

#[test]
fn a_copy_copilot_could_clear_that_was_not_shown_makes_the_plan_stale() {
    let h = home();
    let here = h.folder("local-dev");
    h.set(json!({"extraKnownMarketplaces": {"local-dev": directory(&here)}}));
    let plan = h.list_plan();
    h.install("local-dev", "later");
    h.fail(&plan, "stale");

    let plan = h.add_plan("acme/tools");
    h.install("local-dev", "later-still");
    h.fail(&plan, "stale");
    assert!(h.calls().is_empty());
}

/// The entries the removal takes itself are among its plugins, not among
/// what Copilot may clear besides.
#[test]
fn a_removal_lists_the_other_entries_copilot_may_clear() {
    let h = home();
    let here = h.folder("cleanup-dev");
    h.set(json!({
        "extraKnownMarketplaces": {
            "cleanup-dev": directory(&here),
            "tools": github("acme/tools"),
        },
        "enabledPlugins": {"alpha@cleanup-dev": true},
    }));
    h.install("cleanup-dev", "alpha");
    let info = h.remove_plan("tools", None).market.unwrap();
    assert_eq!(info.cleanup_entries, ["alpha@cleanup-dev"]);
    let info = h.remove_plan("cleanup-dev", None).market.unwrap();
    assert!(info.cleanup_entries.is_empty(), "{info:?}");
}

/// The input is checked before the CLI and the settings: a source with a
/// token is refused in the form whatever else is wrong.
#[test]
fn a_source_with_a_token_is_refused_before_anything_is_looked_at() {
    let h = home();
    write(&h.paths.copilot_settings(), "not json");
    fs::remove_file(h.stub.join("copilot.cmd")).unwrap();
    for source in [
        "https://user:TOKEN@example.com/x.git",
        "https://example.com/m.json?token=TOKEN",
    ] {
        let e = h.plan(add(source), None).unwrap_err();
        assert_eq!(e.code(), "market_source_invalid", "{source}: {e}");
        assert!(!message(&e).contains("TOKEN"), "{e}");
    }
}

#[test]
fn a_removal_acm_cannot_reverse_says_so() {
    let h = home();
    h.set(json!({"extraKnownMarketplaces": {
        "tools": github("acme/tools"),
        "old": {"source": {"source": "git", "url": "git@example.com:o/old.git"}},
    }}));
    let info = h.remove_plan("tools", None).market.unwrap();
    assert!(info.no_readd.is_none(), "{info:?}");
    let plan = h.remove_plan("old", None);
    let said = plan.market.as_ref().unwrap().no_readd.clone().unwrap();
    assert!(said.en().contains("settings.json"), "{}", said.en());
    match &plan.subject {
        Some(Subject::Market(s)) => assert!(s.readd.is_none(), "{s:?}"),
        other => panic!("{other:?}"),
    }
}
