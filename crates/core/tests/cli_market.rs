//! Adding, removing and listing marketplaces end to end (stage M): the
//! request, the plan (`market::manage`), the application by the write
//! engine and what is left, for the three harnesses, with the stand-in
//! CLIs of `cli_stub` in a fake home. The checks of each harness are in
//! `market_manage_{claude,copilot,codex}.rs`; here the same run is followed
//! through: success, already there, each failure's sentence, a stopped CLI,
//! a long output, a change besides (never rolled back), the backup that is
//! not restored, Copilot's refusal and list, and how every CLI was started
//! (`~/.acm/run` and its environment, P1-1). Nothing here touches the real
//! profile or starts a real CLI.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use acm_core::market::catalogs::{self, CopilotListed, row_id};
use acm_core::market::manage::copilot::{plugins_in_refusal, take_answer};
use acm_core::market::manage::{self, MarketPlanRequest, MarketRole};
use acm_core::market::model::Marketplace;
use acm_core::model::HarnessId;
use acm_core::paths::Paths;
use acm_core::safefs::{SafeFs, normalize};
use acm_core::scan;
use acm_core::text::{Describe, Text, has_japanese};
use acm_core::update::OutcomeKind;
use acm_core::write::engine::{self, Applied, Expect, Hooks, Manifest, Plan, PlanKind, WriteError};

const CLAUDE: HarnessId = HarnessId::Claude;
const COPILOT: HarnessId = HarnessId::Copilot;
const CODEX: HarnessId = HarnessId::Codex;
const ALL: [HarnessId; 3] = [CLAUDE, COPILOT, CODEX];

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    stub: PathBuf,
}

/// A fake home whose `claude`, `copilot` and `codex` are the stand-ins.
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

/// Where each harness keeps the manifest of a folder marketplace.
fn manifest_of(harness: HarnessId) -> &'static str {
    match harness {
        CLAUDE => ".claude-plugin/marketplace.json",
        COPILOT => ".github/plugin/marketplace.json",
        _ => ".agents/plugins/marketplace.json",
    }
}

fn add(harness: HarnessId, source: &str) -> MarketPlanRequest {
    MarketPlanRequest::Add {
        harness,
        source: source.into(),
        git_ref: None,
    }
}

fn remove(harness: HarnessId, name: &str) -> MarketPlanRequest {
    MarketPlanRequest::Remove {
        harness,
        marketplace_id: row_id(harness, name),
    }
}

/// Every sentence of `texts` is in both languages, joined in English.
fn english<'a>(texts: impl IntoIterator<Item = &'a Text>) -> String {
    texts
        .into_iter()
        .map(|t| {
            assert!(!t.ja().is_empty() && !has_japanese(t.en()), "{t:?}");
            t.en()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A failure as the screen gets it: its sentences and the CLI's output.
fn said(e: &WriteError) -> (String, String) {
    let problem = e.problem();
    let output = match e {
        WriteError::Cli { output, .. } | WriteError::HasPlugins { output, .. } => {
            output.clone().unwrap_or_default()
        }
        _ => String::new(),
    };
    (english(&problem.lines), output)
}

/// No password, token or user of an address reaches the screen.
fn no_secret(text: &str) {
    assert!(!text.contains("SECRET") && !text.contains("u:p@"), "{text}");
}

impl Home {
    fn folder(&self, harness: HarnessId, name: &str) -> String {
        let dir = self.root.join("sources").join(name);
        write(
            &dir.join(manifest_of(harness)),
            &json!({"name": name, "owner": {"name": "o"}, "plugins": []}).to_string(),
        );
        dir.to_string_lossy().into_owned()
    }

    fn rows(&self, harness: HarnessId) -> Vec<Marketplace> {
        catalogs::read(&self.paths, &SafeFs::new(&self.paths), harness).into_rows()
    }

    fn has_row(&self, harness: HarnessId, name: &str) -> bool {
        self.rows(harness).iter().any(|r| r.name == name)
    }

    fn try_plan(
        &self,
        req: &MarketPlanRequest,
        held: Option<&[CopilotListed]>,
    ) -> Result<Plan, WriteError> {
        manage::plan(&self.paths, &scan::scan(&self.paths), req, held)
    }

    /// A plan, made without starting anything.
    fn plan(&self, req: &MarketPlanRequest) -> Plan {
        let before = self.runs().len();
        let p = self
            .try_plan(req, None)
            .unwrap_or_else(|e| panic!("{req:?}: {e}"));
        assert_eq!(self.runs().len(), before, "planning started a CLI");
        assert_eq!(p.kind, PlanKind::Market);
        assert!(p.changes.is_empty());
        p
    }

    fn apply(&self, p: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, p, &Hooks::default())
    }

    fn done(&self, req: &MarketPlanRequest) -> Applied {
        let p = self.plan(req);
        self.apply(&p)
            .unwrap_or_else(|e| panic!("{req:?}: {e} {e:?}"))
    }

    fn failed(&self, p: &Plan, code: &str) -> (String, String) {
        let e = self.apply(p).unwrap_err();
        assert_eq!(e.code(), code, "{e} {e:?}");
        said(&e)
    }

    /// Every start of a stand-in so far.
    fn runs(&self) -> Vec<Value> {
        fs::read_to_string(self.stub.join("node_modules/stub/runs.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The arguments of every start since `from`.
    fn args_since(&self, from: usize) -> Vec<Vec<String>> {
        self.runs()[from..]
            .iter()
            .map(|r| serde_json::from_value(r["args"].clone()).unwrap())
            .collect()
    }

    /// Every CLI was started in `~/.acm/run` with the marketplaces'
    /// environment (P1-1): git asks for nothing and stays below `~/.acm`,
    /// no variable of git's tracing or settings reaches it, a fake home has
    /// no `gh` and no system settings, and only `claude` gets telemetry
    /// turned off.
    fn started_as_acm_starts_them(&self) {
        let runs = self.runs();
        assert!(!runs.is_empty());
        for run in runs {
            let cli = run["cli"].as_str().unwrap();
            let cwd = PathBuf::from(run["cwd"].as_str().unwrap());
            assert_eq!(
                fs::canonicalize(&cwd).unwrap(),
                fs::canonicalize(self.paths.run_dir()).unwrap(),
                "{run}"
            );
            let env = &run["env"];
            for (k, want) in [
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GCM_INTERACTIVE", "never"),
                ("SSH_ASKPASS_REQUIRE", "never"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("COPILOT_AUTO_UPDATE", "false"),
                ("DISABLE_AUTOUPDATER", "1"),
            ] {
                assert_eq!(env[k], want, "{k}: {run}");
            }
            assert_eq!(
                env["GIT_CEILING_DIRECTORIES"]
                    .as_str()
                    .map(|s| normalize(Path::new(s))),
                Some(normalize(&self.paths.state_dir())),
                "{run}"
            );
            let telemetry = if cli == "claude" {
                json!("1")
            } else {
                Value::Null
            };
            assert_eq!(env["DISABLE_TELEMETRY"], telemetry, "{run}");
            assert_eq!(run["gh"], false, "{run}");
            assert_eq!(run["gitVars"], json!([]), "{run}");
        }
        let left: Vec<_> = fs::read_dir(self.paths.run_dir()).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    fn backups(&self) -> Vec<Manifest> {
        engine::list_backups(&self.paths)
    }

    /// The newest backup is a marketplace's with `status`: recorded for the
    /// person, with no entries, and acm does not restore it.
    fn last_backup(&self, status: &str) -> Manifest {
        let mut all = self.backups();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        let m = all.pop().expect("a backup");
        assert_eq!(m.status, status, "{:?}", m.title);
        assert_eq!(engine::backup_kind(&m), PlanKind::Market);
        assert!(m.entries.is_empty());
        let why = acm_core::update::restore::restorable(&m).unwrap_err();
        english([&why]);
        let e = engine::plan_restore(&self.paths, &m.id).unwrap_err();
        assert_eq!(e.code(), "not_restorable");
        m
    }
}

fn expect_role(p: &Plan) -> Vec<MarketRole> {
    p.commands
        .iter()
        .map(|c| match &c.expect {
            Expect::Market(m) => m.role,
            other => panic!("{other:?}"),
        })
        .collect()
}

// ---- success ---------------------------------------------------------------------

/// A folder marketplace added and removed again by each harness's CLI.
#[test]
fn each_harness_adds_and_removes_a_folder() {
    let h = home();
    for harness in ALL {
        let dir = h.folder(harness, "tools");
        let done = h.done(&add(harness, &dir));
        let o = done.outcome.clone().unwrap();
        assert_eq!(o.kind, OutcomeKind::Added, "{harness:?}");
        assert_eq!(o.name.as_deref(), Some("tools"));
        assert_eq!(o.marketplace_id, Some(row_id(harness, "tools")));
        english(&done.notes);
        assert!(h.has_row(harness, "tools"), "{harness:?}");
        h.last_backup("applied");

        let done = h.done(&remove(harness, "tools"));
        let o = done.outcome.clone().unwrap();
        assert_eq!(o.kind, OutcomeKind::Removed, "{harness:?}");
        let readd = o.readd.expect("how to add it again");
        assert_eq!(readd.harness(), harness);
        assert!(!h.has_row(harness, "tools"), "{harness:?}");
        h.last_backup("applied");
    }
    assert_eq!(h.backups().len(), 6);
    h.started_as_acm_starts_them();
}

/// A remote one added a second time: Claude Code and Codex say it is there
/// (not an addition to undo), Copilot's CLI refuses.
#[test]
fn a_marketplace_added_again() {
    let h = home();
    for harness in [CLAUDE, CODEX] {
        let first = h.done(&add(harness, "acme/tools"));
        assert_eq!(first.outcome.unwrap().kind, OutcomeKind::Added);
        let again = h.done(&add(harness, "acme/tools"));
        let o = again.outcome.unwrap();
        assert_eq!(o.kind, OutcomeKind::AlreadyAdded, "{harness:?}");
        english(&again.notes);
    }
    h.done(&add(COPILOT, "acme/tools"));
    let (lines, output) = h.failed(&h.plan(&add(COPILOT, "acme/tools")), "cli_failed");
    assert!(output.contains("already added"), "{lines} / {output}");
    h.started_as_acm_starts_them();
}

// ---- failures ---------------------------------------------------------------------

/// Each of Claude Code's `failureCode`s has a sentence of its own; Copilot's
/// and Codex's words are shown as they are, masked.
#[test]
fn every_failure_says_what_happened() {
    let h = home();
    for (source, sentence) in [
        ("acme/invalid-x", "did not accept the form"),
        ("acme/notconf-x", "not registered in Claude Code"),
        (
            "acme/perm-x",
            "private, does not exist, or cannot be reached",
        ),
        (
            "acme/unknown-x",
            "Claude Code reported a failure: Something",
        ),
    ] {
        let (lines, output) = h.failed(&h.plan(&add(CLAUDE, source)), "cli_failed");
        assert!(lines.contains(sentence), "{source}: {lines}");
        no_secret(&lines);
        no_secret(&output);
        h.last_backup("failed");
    }
    for source in ["acme/invalid-x", "acme/perm-x", "acme/unknown-x"] {
        for harness in [COPILOT, CODEX] {
            let (lines, output) = h.failed(&h.plan(&add(harness, source)), "cli_failed");
            no_secret(&lines);
            no_secret(&output);
            assert!(!output.is_empty(), "{harness:?} {source}: {lines}");
            if harness == CODEX && source.contains("unknown") {
                assert!(lines.contains("Codex reported a failure"), "{lines}");
            }
        }
    }
    // A removal the CLI refuses.
    write(
        &h.paths.codex_config(),
        "[marketplaces.notconf-x]\nsource_type = 'local'\nsource = 'C:\\nowhere'\n",
    );
    let (lines, output) = h.failed(&h.plan(&remove(CODEX, "notconf-x")), "cli_failed");
    assert!(
        lines.contains("not configured") || output.contains("not configured"),
        "{lines} / {output}"
    );
    h.started_as_acm_starts_them();
}

/// A CLI that never ends is stopped (its job and what it started), and the
/// failure says what a stopped clone may leave.
#[test]
fn a_hung_cli_is_stopped() {
    let h = home();
    for (harness, left) in [
        (CLAUDE, None),
        (COPILOT, Some(".copilot-clone-")),
        (CODEX, Some(".staging")),
    ] {
        let mut p = h.plan(&add(harness, "acme/hang-x"));
        p.commands[0].timeout = Some(Duration::from_secs(3));
        let (lines, _) = h.failed(&p, "cli_timeout");
        if let Some(left) = left {
            assert!(lines.contains(left), "{harness:?}: {lines}");
        }
        h.last_backup("failed");
    }
    h.started_as_acm_starts_them();
}

/// The answer comes last: a long output before it is cut from the front.
#[test]
fn the_end_of_a_long_output_is_read() {
    let h = home();
    for harness in ALL {
        let done = h.done(&add(harness, "acme/flood-tools"));
        assert_eq!(
            done.outcome.unwrap().kind,
            OutcomeKind::Added,
            "{harness:?}"
        );
        let done = h.done(&remove(harness, "flood-tools"));
        assert_eq!(
            done.outcome.unwrap().kind,
            OutcomeKind::Removed,
            "{harness:?}"
        );
    }
    h.started_as_acm_starts_them();
}

/// A change besides the one asked for, and a success that did nothing, fail;
/// nothing is put back. The same values in another order are fine.
#[test]
fn what_else_changed_fails_and_stays() {
    for harness in ALL {
        let h = home();
        let (lines, _) = h.failed(&h.plan(&add(harness, "acme/extra-tools")), "cli_unexpected");
        assert!(lines.contains("changed"), "{harness:?}: {lines}");
        let file = match harness {
            CLAUDE => h.paths.claude_settings(),
            COPILOT => h.paths.copilot_settings(),
            _ => h.paths.codex_config(),
        };
        let left = fs::read_to_string(&file).unwrap();
        assert!(
            left.contains("changed-by-the-cli") && left.contains("extra-tools"),
            "{harness:?}: rolled back: {left}"
        );
        h.last_backup("failed");

        h.failed(&h.plan(&add(harness, "acme/noop-tools")), "cli_failed");
        h.last_backup("failed");

        let done = h.done(&add(harness, "acme/reorder-tools"));
        assert_eq!(
            done.outcome.unwrap().kind,
            OutcomeKind::Added,
            "{harness:?}"
        );
        h.started_as_acm_starts_them();
    }
}

// ---- Copilot ------------------------------------------------------------------------

/// Copilot refuses a removal for plugins the files did not show: acm says
/// which and does not run it again with `--force`.
#[test]
fn copilot_refuses_a_removal_with_plugins() {
    let h = home();
    h.done(&add(COPILOT, "acme/deps-tools"));
    let p = h.plan(&remove(COPILOT, "deps-tools"));
    assert!(!p.market.as_ref().unwrap().force);
    let from = h.runs().len();
    let (lines, output) = h.failed(&p, "market_has_plugins");
    assert!(lines.contains("alpha") && lines.contains("beta"), "{lines}");
    assert_eq!(plugins_in_refusal(&output), ["alpha", "beta"], "{output}");
    let started = h.args_since(from);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(!started[0].iter().any(|a| a == "--force"), "{started:?}");
    assert!(h.has_row(COPILOT, "deps-tools"));
    // The addition's record may be of the same second, and their order is
    // then not decided: the removal's is found by its plan.
    let all = h.backups();
    let m = all.iter().find(|m| m.id == p.backup_id).expect("a backup");
    assert_eq!(m.status, "failed", "{:?}", m.title);
    assert_eq!(engine::backup_kind(m), PlanKind::Market);
    h.started_as_acm_starts_them();
}

/// Copilot's own list is asked by a plan; a row only it has is removed and
/// checked against the list again.
#[test]
fn copilots_list_and_a_row_only_it_has() {
    let h = home();
    h.done(&add(COPILOT, "acme/team-tools"));
    write(
        &h.paths.copilot_settings(),
        &json!({"extraKnownMarketplaces": {"perm-tools": {"source": {
            "source": "github", "repo": "acme/perm-tools"}}}})
        .to_string(),
    );
    let list = h.plan(&MarketPlanRequest::List { harness: COPILOT });
    assert_eq!(list.commands.len(), 1);
    assert_eq!(
        list.commands[0].args,
        ["plugin", "marketplace", "list", "--json"]
    );
    assert_eq!(list.commands[0].timeout, Some(Duration::from_secs(45)));
    assert_eq!(list.kept, [h.paths.copilot_settings()]);
    let done = h.apply(&list).unwrap();
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Listed);
    let answer = take_answer(&h.paths).expect("an answer");
    assert!(answer.info().ok);
    let held = answer.result.expect("a list");
    assert_eq!(take_answer(&h.paths), None, "taken once");
    assert!(held.iter().any(|l| l.name == "team-tools"), "{held:?}");
    for l in &held {
        no_secret(&l.source);
    }

    let p = h
        .try_plan(&remove(COPILOT, "team-tools"), Some(&held))
        .unwrap();
    assert_eq!(expect_role(&p), [MarketRole::Run, MarketRole::Check]);
    let from = h.runs().len();
    let done = h.apply(&p).unwrap();
    assert_eq!(done.outcome.unwrap().kind, OutcomeKind::Removed);
    assert_eq!(h.args_since(from).len(), 2);
    h.last_backup("applied");
    h.started_as_acm_starts_them();
}
