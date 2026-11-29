//! The foundation of the updates (P5) in the write engine, in a fake home:
//! the folders a plan may make (`dir_roots`), the files it only keeps a
//! copy of (`kept`), the kind and subject a backup records, the commands
//! of an update and their checks (`Expect`), and that older versions of
//! acm still read the backups of an update. Nothing here touches the real
//! profile or starts a real CLI.

mod cli_stub;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use acm_core::model::{HarnessId, UpdateCode, UpdateMethod};
use acm_core::paths::Paths;
use acm_core::update::{OutcomeKind, UndoScope, UpdatePlanInfo};
use acm_core::write::engine::{
    self, Change, CliCommand, Expect, Format, Hooks, Plan, PlanKind, Role, Snap, WriteError,
};
use acm_core::write::subject::{LockUndo, Subject, UpdateSubject};
use serde::Deserialize;

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".agents").join("skills").join("pdf")).unwrap();
    Home {
        paths: Paths::from_home(&root),
        root,
        _tmp: tmp,
    }
}

impl Home {
    fn skill(&self) -> PathBuf {
        self.paths.shared_skills().join("pdf")
    }
}

fn file(path: PathBuf, before: Snap, after: Snap) -> Change {
    Change {
        path,
        before,
        after,
        format: Format::Raw,
        role: Role::File,
        summary: None,
        warning: None,
    }
}

fn bytes(b: &[u8]) -> Snap {
    Snap::File(b.to_vec())
}

fn subject(h: &Home) -> UpdateSubject {
    UpdateSubject {
        asset_name: "pdf".into(),
        method: UpdateMethod::SkillLock,
        from: "1111111".into(),
        to: "2222222".into(),
        origin: "owner/repo".into(),
        lock: Some(LockUndo {
            file: h.paths.skill_lock(),
            key: "pdf".into(),
            skill_folder_hash: "1".repeat(40),
            updated_at: Some("2026-01-01T00:00:00.000Z".into()),
            commit: None,
            commit_after: None,
            entry: None,
        }),
        git: None,
        created_dirs: Vec::new(),
        dir_roots: vec![h.skill()],
        assets: Vec::new(),
    }
}

/// An update plan of the skill folder: `changes` under the folder, which
/// is declared as the root.
fn update_plan(h: &Home, changes: Vec<Change>) -> Plan {
    let s = subject(h);
    Plan::new(
        PlanKind::Update,
        s.title(),
        Some("skill-id".into()),
        None,
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(s))
    .with_dir_roots(vec![h.skill()])
    .with_update(UpdatePlanInfo {
        method: UpdateMethod::SkillLock,
        asset_id: "skill-id".into(),
        asset_name: "pdf".into(),
        from: "1111111".into(),
        to: "2222222".into(),
        origin: "owner/repo".into(),
        readers: vec![HarnessId::Claude],
        restart: false,
        undo: UndoScope::Full,
        folder: None,
        commits: None,
        network: Vec::new(),
        cautions: Vec::new(),
        affected_assets: Vec::new(),
        other_files: None,
        git: None,
        plugin: None,
    })
}

fn manifest_value(paths: &Paths, id: &str) -> serde_json::Value {
    let text = fs::read(paths.backups_dir().join(id).join("manifest.json")).unwrap();
    serde_json::from_slice(&text).unwrap()
}

// ---- dir_roots ---------------------------------------------------------------------

/// New subfolders of the declared folder are made; the backup records an
/// update as a switch, with its subject; the restore declares the folder
/// again and puts everything back.
#[test]
fn an_update_makes_new_folders_under_its_root() {
    let h = home();
    let root = h.skill();
    fs::write(root.join("SKILL.md"), b"old").unwrap();
    let plan = update_plan(
        &h,
        vec![
            file(root.join("SKILL.md"), bytes(b"old"), bytes(b"new")),
            file(
                root.join("scripts").join("deep").join("run.py"),
                Snap::Absent,
                bytes(b"print(1)"),
            ),
        ],
    );
    assert_eq!(plan.held_bytes(), 3 + 3 + 8);
    let done = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap();
    assert_eq!(fs::read(root.join("SKILL.md")).unwrap(), b"new");
    assert_eq!(
        fs::read(root.join("scripts/deep/run.py")).unwrap(),
        b"print(1)"
    );
    assert!(done.notes.is_empty());
    let out = done.outcome.expect("an update says how it ended");
    assert_eq!(out.kind, OutcomeKind::Updated);
    assert_eq!(out.from.as_deref(), Some("1111111"));
    assert_eq!(out.to.as_deref(), Some("2222222"));

    let v = manifest_value(&h.paths, &done.backup_id);
    assert_eq!(v["kind"], "toggle", "{v}");
    assert_eq!(v["subject"]["type"], "update");
    assert_eq!(v["title"], "「pdf」を更新する");
    let m = engine::read_backup(&h.paths, &done.backup_id).unwrap();
    assert_eq!(m.kind, PlanKind::Toggle);
    assert_eq!(engine::backup_kind(&m), PlanKind::Update);
    assert_eq!(engine::backup_title(&m).en(), "Update “pdf”");

    let r = engine::plan_restore(&h.paths, &done.backup_id).unwrap();
    assert_eq!(r.kind, PlanKind::Restore);
    assert_eq!(r.dir_roots, vec![root.clone()]);
    assert_eq!(r.title.ja(), "バックアップから戻す: 「pdf」を更新する");
    let Some(Subject::Restore {
        update_base,
        legacy_title,
        ..
    }) = &r.subject
    else {
        panic!("{:?}", r.subject);
    };
    assert_eq!(
        update_base.as_ref().map(|u| u.method),
        Some(UpdateMethod::SkillLock)
    );
    assert_eq!(legacy_title.as_deref(), Some("「pdf」を更新する"));
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    assert_eq!(fs::read(root.join("SKILL.md")).unwrap(), b"old");
    assert!(!root.join("scripts/deep/run.py").exists());
    // Folders that became empty are left (no pruning in this version).
    assert!(root.join("scripts/deep").is_dir());
}

/// A failed write takes back the folders it made; the root stays.
#[test]
fn a_failed_update_takes_its_new_folders_back() {
    let h = home();
    let root = h.skill();
    let second = root.join("b").join("c").join("two.txt");
    let plan = update_plan(
        &h,
        vec![
            file(root.join("a").join("one.txt"), Snap::Absent, bytes(b"1")),
            file(second.clone(), Snap::Absent, bytes(b"2")),
        ],
    );
    let hooks = Hooks {
        fail_put: Some(Box::new(move |p: &Path| p == second.as_path())),
        ..Hooks::default()
    };
    let err = engine::apply(&h.paths, &plan, &hooks).unwrap_err();
    assert_eq!(err.code(), "io", "{err}");
    assert!(
        !root.join("a").exists(),
        "a folder made by the update is left"
    );
    assert!(
        !root.join("b").exists(),
        "a folder made by the update is left"
    );
    assert!(root.is_dir());
}

/// Folders are made only strictly under a root, compared part by part: not
/// beside it (`pdf-tools`), not the root itself, and not through a root
/// that is a link.
#[test]
fn folders_are_made_only_under_the_root() {
    let h = home();
    let root = h.skill();
    let sibling = h.paths.shared_skills().join("pdf-tools");
    // A change beside the root is refused before anything is written.
    let plan = update_plan(
        &h,
        vec![file(
            sibling.join("x").join("y.md"),
            Snap::Absent,
            bytes(b"x"),
        )],
    );
    let err = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    assert!(err.to_string().contains("外"), "{err}");
    assert!(!sibling.exists());
    assert!(engine::list_backups(&h.paths).is_empty());
    // The root itself is not a file change of the plan.
    let plan = update_plan(&h, vec![file(root.clone(), Snap::Absent, bytes(b"x"))]);
    assert_eq!(
        engine::apply(&h.paths, &plan, &Hooks::default())
            .unwrap_err()
            .code(),
        "unsupported"
    );
    // A root that is missing is refused.
    fs::remove_dir_all(&root).unwrap();
    let plan = update_plan(
        &h,
        vec![file(root.join("new.md"), Snap::Absent, bytes(b"x"))],
    );
    assert_eq!(
        engine::apply(&h.paths, &plan, &Hooks::default())
            .unwrap_err()
            .code(),
        "unsupported"
    );
    assert!(!root.exists());
}

#[cfg(windows)]
#[test]
fn a_root_that_is_a_link_is_refused() {
    let h = home();
    let real = h.root.join("elsewhere");
    fs::create_dir_all(&real).unwrap();
    let root = h.skill();
    fs::remove_dir_all(&root).unwrap();
    junction::create(&real, &root).unwrap();
    let plan = update_plan(
        &h,
        vec![file(root.join("a").join("x.md"), Snap::Absent, bytes(b"x"))],
    );
    let err = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "link", "{err}");
    assert!(!real.join("a").exists());
}

/// Without roots, folders are made under `~/.acm` only, part by part:
/// `~/.acm-x` is not `~/.acm`.
#[test]
fn the_state_folder_is_compared_part_by_part() {
    let h = home();
    let inside = h.paths.state_dir().join("new").join("x.json");
    let beside = h.root.join(".acm-x").join("new").join("x.json");
    let switch = |p: &Path| {
        Plan::new(
            PlanKind::Toggle,
            acm_core::text!("テスト", "Test"),
            None,
            None,
            vec![Change {
                role: Role::Config,
                ..file(p.to_path_buf(), Snap::Absent, bytes(b"{}"))
            }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    };
    engine::apply(&h.paths, &switch(&inside), &Hooks::default()).unwrap();
    assert!(inside.is_file());
    let err = engine::apply(&h.paths, &switch(&beside), &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    assert!(err.to_string().contains("フォルダーがありません"), "{err}");
    assert!(!h.root.join(".acm-x").exists());
}

// ---- kept ------------------------------------------------------------------------

/// Files kept for the record are copied (`k<i>.bin`) and listed, never
/// restored.
#[test]
fn kept_files_are_copied_and_not_restored() {
    let h = home();
    let root = h.skill();
    let record = h.paths.claude_installed_plugins();
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    fs::write(&record, b"{\"v\":1}").unwrap();
    let missing = h.paths.claude_settings();
    let plan = update_plan(&h, vec![file(root.join("a.md"), Snap::Absent, bytes(b"a"))])
        .with_kept(vec![record.clone(), missing.clone()]);
    let done = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap();
    let m = engine::read_backup(&h.paths, &done.backup_id).unwrap();
    assert_eq!(m.kept.len(), 2);
    assert_eq!(m.kept[0].path, record);
    assert_eq!(m.kept[0].blob.as_deref(), Some("k0.bin"));
    assert_eq!(
        fs::read(done.backup_dir.join("k0.bin")).unwrap(),
        b"{\"v\":1}"
    );
    assert_eq!(m.kept[1].blob, None);
    assert_eq!(m.kept[1].digest, Snap::Absent.digest());
    fs::write(&record, b"{\"v\":2}").unwrap();
    let r = engine::plan_restore(&h.paths, &done.backup_id).unwrap();
    assert!(
        r.changes.iter().all(|c| c.path != record),
        "{:?}",
        r.changes
    );
}

// ---- the digest ------------------------------------------------------------------

#[test]
fn the_digest_covers_roots_kept_and_commands() {
    let (h, _stub) = with_stub(home());
    let base = update_plan(
        &h,
        vec![file(h.skill().join("a"), Snap::Absent, bytes(b"a"))],
    );
    let d = base.digest.clone();
    assert_ne!(base.clone().with_dir_roots(Vec::new()).digest, d);
    assert_ne!(
        base.clone()
            .with_kept(vec![h.paths.claude_settings()])
            .digest,
        d
    );
    let cmd = command(
        &h,
        Expect::PluginUpdate {
            harness: HarnessId::Claude,
            key: "demo@market".into(),
            installed: h.paths.claude_installed_plugins(),
            settings: h.paths.claude_settings(),
            record: "r".into(),
            cleanup: Vec::new(),
        },
    );
    let with =
        |c: CliCommand| engine::plan_digest_with(&base.id, &[], &[c], &base.dir_roots, &base.kept);
    let one = with(cmd.clone());
    let mut other = cmd.clone();
    other.cwd = Some(h.root.join("elsewhere"));
    assert_ne!(with(other), one);
    let mut other = cmd.clone();
    other.expect = Expect::PluginUpdate {
        harness: HarnessId::Claude,
        key: "other@market".into(),
        installed: h.paths.claude_installed_plugins(),
        settings: h.paths.claude_settings(),
        record: "r".into(),
        cleanup: Vec::new(),
    };
    assert_ne!(with(other), one);
    let mut other = cmd.clone();
    other.expect = Expect::PluginUpdate {
        harness: HarnessId::Claude,
        key: "demo@market".into(),
        installed: h.paths.claude_installed_plugins(),
        settings: h.paths.claude_settings(),
        record: "another record".into(),
        cleanup: Vec::new(),
    };
    assert_ne!(with(other), one);
    // The entries the confirmation named as ones Copilot may take out.
    let mut other = cmd.clone();
    other.expect = Expect::PluginUpdate {
        harness: HarnessId::Claude,
        key: "demo@market".into(),
        installed: h.paths.claude_installed_plugins(),
        settings: h.paths.claude_settings(),
        record: "r".into(),
        cleanup: vec!["dplug@dirmkt".into()],
    };
    assert_ne!(with(other), one);
    // Without roots and kept files, the digest is the one of P4.
    assert_eq!(
        engine::plan_digest_with(&base.id, &base.changes, &[], &[], &[]),
        engine::plan_digest(&base.id, &base.changes, &[])
    );
}

// ---- commands of an update -------------------------------------------------------

/// A command of the stand-in `claude` (found on the test path of
/// [`with_stub`]; never the real one).
fn command(h: &Home, expect: Expect) -> CliCommand {
    let spec = acm_core::cli::resolve_in("claude", &h.paths.cli_search()).unwrap();
    let (resolved, runner) = CliCommand::launch_shown(&h.paths, &spec);
    CliCommand {
        harness: Some(HarnessId::Claude),
        program: "claude".into(),
        args: vec!["plugin".into(), "update".into(), "demo@market".into()],
        resolved,
        runner,
        launch: CliCommand::launch_of(&spec),
        asset_id: "plugin-id".into(),
        expect,
        cwd: Some(h.paths.run_dir()),
        cwd_shown: Some("~/.acm/run".into()),
        timeout: Some(Duration::from_secs(300)),
    }
}

fn with_stub(h: Home) -> (Home, PathBuf) {
    let stub = h.root.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = h.paths.clone().with_cli_path(path);
    (Home { paths, ..h }, stub)
}

fn plugin_expect(h: &Home) -> Expect {
    Expect::PluginUpdate {
        harness: HarnessId::Claude,
        key: "demo@market".into(),
        installed: h.paths.claude_installed_plugins(),
        settings: h.paths.claude_settings(),
        record: "r".into(),
        cleanup: Vec::new(),
    }
}

/// An update's commands come alone: no file changes, no switches beside.
#[test]
fn an_update_command_is_not_mixed() {
    let (h, _stub) = with_stub(home());
    let cmd = command(&h, plugin_expect(&h));
    assert!(engine::check_mixed(&[], std::slice::from_ref(&cmd)).is_ok());
    let edit = Change {
        role: Role::Config,
        ..file(h.paths.claude_settings(), Snap::Absent, bytes(b"{}"))
    };
    let err =
        engine::check_mixed(std::slice::from_ref(&edit), std::slice::from_ref(&cmd)).unwrap_err();
    assert_eq!(err.code(), "unsupported");
    let switch = CliCommand {
        expect: Expect::Switch {
            file: h.paths.claude_settings(),
            key: vec!["enabledPlugins".into(), "demo@market".into()],
            enabled: true,
        },
        ..cmd.clone()
    };
    let err = engine::check_mixed(&[], &[cmd, switch.clone()]).unwrap_err();
    assert!(err.to_string().contains("種類の違うコマンド"), "{err}");
    // A switch alone, with its predicted settings file, is as before.
    assert!(engine::check_mixed(std::slice::from_ref(&edit), &[switch]).is_ok());
}

/// The check before an update's command runs first: when it refuses
/// (the skeletons do), nothing is started and no backup is made.
#[test]
fn an_update_command_starts_nothing_when_its_precheck_refuses() {
    let (h, stub) = with_stub(home());
    let plan = Plan::new(
        PlanKind::Update,
        acm_core::text!("テスト", "Test"),
        None,
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_commands(vec![command(&h, plugin_expect(&h))]);
    let err = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err}");
    assert!(
        !stub.join("node_modules/stub/calls.log").exists(),
        "the CLI was started"
    );
    assert!(engine::list_backups(&h.paths).is_empty());
}

/// A command's own time limit comes first; a test's applies otherwise.
/// The CLIs' updates keep the end of their output (their answer is last).
#[test]
fn limits_and_environment_of_an_update_command() {
    use acm_core::update::{env_for, limits_for};
    let (h, _stub) = with_stub(home());
    let mut cmd = command(&h, plugin_expect(&h));
    let l = limits_for(&cmd, Some(Duration::from_secs(2)));
    assert_eq!(l.timeout, Duration::from_secs(300));
    assert!(l.keep_tail);
    cmd.timeout = None;
    assert_eq!(
        limits_for(&cmd, Some(Duration::from_secs(2))).timeout,
        Duration::from_secs(2)
    );
    assert_eq!(
        limits_for(&cmd, None).timeout,
        acm_core::cli::RunLimits::default().timeout
    );
    let env = env_for(&h.paths, &cmd);
    assert_eq!(env.cwd.as_deref(), Some(h.paths.run_dir().as_path()));
    assert!(env.vars.iter().any(|(k, _)| k == "CLAUDE_CONFIG_DIR"));
    // git gets its own environment.
    cmd.expect = Expect::GitFastForward {
        toplevel: h.root.join("repo"),
        branch: "main".into(),
        from: "a".repeat(40),
        to: "b".repeat(40),
    };
    assert!(!limits_for(&cmd, None).keep_tail);
    let env = env_for(&h.paths, &cmd);
    assert!(
        env.vars
            .iter()
            .any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v == "0")
    );
    assert!(!env.vars.iter().any(|(k, _)| k == "GIT_OPTIONAL_LOCKS"));
    // The switches of P4b keep the default limits.
    cmd.expect = Expect::Switch {
        file: h.paths.claude_settings(),
        key: vec!["enabledPlugins".into()],
        enabled: true,
    };
    assert!(!limits_for(&cmd, None).keep_tail);
}

/// A command of git has no harness; the screen gets its folder as `cwd`.
#[test]
fn commands_on_the_wire() {
    let (h, _stub) = with_stub(home());
    let mut cmd = command(&h, plugin_expect(&h));
    let v = serde_json::to_value(&cmd).unwrap();
    assert_eq!(v["harness"], "claude");
    assert_eq!(v["cwd"], "~/.acm/run");
    assert!(v.get("expect").is_none() && v.get("timeout").is_none());
    cmd.harness = None;
    cmd.cwd_shown = None;
    let v = serde_json::to_value(&cmd).unwrap();
    assert!(v.get("harness").is_none() && v.get("cwd").is_none(), "{v}");
}

// ---- restores ------------------------------------------------------------------------

/// The backup of an update by an official CLI cannot be restored by acm.
#[test]
fn an_update_by_a_cli_is_not_restorable() {
    let h = home();
    let mut s = subject(&h);
    s.method = UpdateMethod::ClaudePlugin;
    s.lock = None;
    s.dir_roots = Vec::new();
    let plan = Plan::new(
        PlanKind::Update,
        s.title(),
        None,
        None,
        vec![file(h.skill().join("x"), Snap::Absent, bytes(b"x"))],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(s))
    .with_dir_roots(vec![h.skill()]);
    let done = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap();
    let m = engine::read_backup(&h.paths, &done.backup_id).unwrap();
    assert!(acm_core::update::restore::restorable(&m).is_err());
    let err = engine::plan_restore(&h.paths, &done.backup_id).unwrap_err();
    assert_eq!(err.code(), UpdateCode::NotRestorable.as_str());
    assert!(matches!(err, WriteError::Refused { .. }));
    assert!(err.problem_en().contains("official CLI"), "{err}");
}

trait En {
    fn problem_en(&self) -> String;
}

impl En for WriteError {
    fn problem_en(&self) -> String {
        use acm_core::text::Describe;
        self.problem().message().en().to_string()
    }
}

// ---- older versions of acm ---------------------------------------------------------------

// `manifest.json` as the versions before P5 read it: their definitions,
// frozen here (the current types would accept what they refuse).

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

/// An update's backup, and the backup of its restore, stay in the list of
/// older versions: the kind is `toggle` / `restore`, the subject they do
/// not know is skipped (their title is the Japanese one), the restore's
/// subject reads with the title of the update, and only roles they know
/// are written.
#[test]
fn older_versions_read_the_backups_of_an_update() {
    let h = home();
    let root = h.skill();
    fs::write(root.join("SKILL.md"), b"old").unwrap();
    let plan = update_plan(
        &h,
        vec![file(root.join("SKILL.md"), bytes(b"old"), bytes(b"new"))],
    )
    .with_kept(vec![h.paths.claude_settings()]);
    let done = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap();
    let text = fs::read(done.backup_dir.join("manifest.json")).unwrap();
    let old: OldManifest = serde_json::from_slice(&text).unwrap();
    assert!(matches!(old.kind, OldPlanKind::Toggle));
    assert_eq!(old.subject, None, "an update is not a subject they know");
    assert_eq!(old.title, "「pdf」を更新する");
    assert_eq!(old.entries.len(), 1);
    assert_eq!(old.entries[0].role, OldRole::File);

    let r = engine::plan_restore(&h.paths, &done.backup_id).unwrap();
    let back = engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    let text = fs::read(back.backup_dir.join("manifest.json")).unwrap();
    let old: OldManifest = serde_json::from_slice(&text).unwrap();
    assert!(matches!(old.kind, OldPlanKind::Restore));
    assert_eq!(
        old.subject,
        Some(OldSubject::Restore {
            of_id: Some(done.backup_id.clone()),
            base: None,
            depth: 1,
            legacy_title: Some("「pdf」を更新する".into()),
        })
    );
}

/// A backup with no entries (git and CLI updates) is one older versions
/// stop at ("nothing to restore"): their rule, run on the frozen reading.
#[test]
fn older_versions_restore_nothing_of_a_command_update() {
    let h = home();
    let mut s = subject(&h);
    s.method = UpdateMethod::Git;
    s.lock = None;
    let m = engine::Manifest {
        version: 1,
        id: "20261127-101500-1a2b3c".into(),
        created_at: "2026-11-27T10:15:00Z".into(),
        kind: PlanKind::Update.manifest_kind(),
        title: s.title().ja().to_string(),
        subject: Some(Subject::Update(s)),
        asset_id: None,
        status: "applied".into(),
        entries: Vec::new(),
        commands: vec!["git".into()],
        kept: Vec::new(),
    };
    let text = serde_json::to_string(&m).unwrap();
    let old: OldManifest = serde_json::from_str(&text).unwrap();
    assert!(
        old.entries.is_empty(),
        "the older rule finds nothing to restore"
    );
    assert_eq!(old.title, "「pdf」のリポジトリを git で更新する");
    // The new acm undoes a git update with `reset --keep` from where its
    // record says (`update_restore.rs`); this record says nowhere, so it
    // is not restored either.
    let dir = h.paths.backups_dir().join(&m.id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), &text).unwrap();
    let err = engine::plan_restore(&h.paths, &m.id).unwrap_err();
    assert_eq!(err.code(), UpdateCode::NotRestorable.as_str(), "{err}");
}

// ---- the codes ---------------------------------------------------------------------

/// Every code of the updates is in the screen's `WriteErrorCode`, once.
#[test]
fn every_update_code_is_known_to_the_screen() {
    let types = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/types.ts");
    let text = fs::read_to_string(types).unwrap();
    let start = text.find("export type WriteErrorCode").unwrap();
    let end = start + text[start..].find(';').unwrap();
    let union = &text[start..end];
    for c in UpdateCode::ALL {
        let quoted = format!("'{}'", c.as_str());
        assert_eq!(union.matches(&quoted).count(), 1, "{}", c.as_str());
        assert_eq!(UpdateCode::parse(c.as_str()), Some(c));
        assert_eq!(
            serde_json::to_value(c).unwrap(),
            serde_json::json!(c.as_str())
        );
    }
    let mut names: Vec<&str> = UpdateCode::ALL.iter().map(|c| c.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), UpdateCode::ALL.len());
}
