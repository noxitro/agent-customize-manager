//! The English of the writes: every [`WriteError`] has its English, real
//! failures, summaries, notes and titles read in English, and
//! `manifest.json` stays readable by the versions before `subject` (and
//! theirs by this one). Nothing here touches the real profile: every path
//! is under a temp dir.

mod cli_stub;
mod fixture;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use acm_core::model::{HarnessId, Kind};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::scan;
use acm_core::text::{Describe, Problem, Text, has_japanese};
use acm_core::write::display;
use acm_core::write::engine::{
    self, Change, Format, Hooks, LinkKind, Plan, PlanKind, PluginsRefusal, Role, Snap, WriteError,
};
use acm_core::write::subject::{Subject, ToggleSubject};
use acm_core::write::toggle::{self, Request};
use serde::Deserialize;

const DIR: &str = "~/.acm/backups/20261127-101500-1a2b3c";

/// Both languages are there, and the English holds no Japanese.
fn english(t: &Text, what: &str) {
    assert!(!t.ja().is_empty(), "{what}: no Japanese ({t:?})");
    assert!(!t.en().is_empty(), "{what}: no English ({t:?})");
    assert!(!has_japanese(t.en()), "{what}: {}", t.en());
    if has_japanese(t.ja()) {
        assert_ne!(t.ja(), t.en(), "{what}: the English is the Japanese");
    }
}

/// Every part of a problem has its English.
fn problem_in_english(p: &Problem, what: &str) {
    assert!(!p.lines.is_empty(), "{what}: no lines");
    for l in &p.lines {
        english(l, what);
    }
    if let Some(s) = &p.state {
        english(s, what);
    }
    if let Some(b) = &p.backup {
        english(&b.text, what);
        assert!(b.text.en().contains(&b.dir), "{what}: {}", b.text.en());
    }
    english(&p.message(), what);
}

fn english_lines(p: &Problem) -> Vec<&str> {
    p.lines.iter().map(Text::en).collect()
}

// ---- every variant ---------------------------------------------------------------

/// The variant's number; no wildcard, so a new variant fails to compile here
/// until it has a sample.
fn variant_index(e: &WriteError) -> usize {
    match e {
        WriteError::Denied(_) => 0,
        WriteError::Link(_) => 1,
        WriteError::Stale(_) => 2,
        WriteError::StaleLaunch(_) => 3,
        WriteError::Parse(..) => 4,
        WriteError::Unsupported(_) => 5,
        WriteError::Io(_) => 6,
        WriteError::Verify(_) => 7,
        WriteError::Backup(_) => 8,
        WriteError::Cli { .. } => 9,
        WriteError::CliStart { .. } => 10,
        WriteError::RollbackFailed { .. } => 11,
        WriteError::Refused { .. } => 12,
        WriteError::HasPlugins { .. } => 13,
    }
}

const VARIANTS: usize = 14;

/// One or more of each variant, with ASCII arguments.
fn samples() -> Vec<WriteError> {
    vec![
        WriteError::Denied("~/.claude/.credentials.json".into()),
        WriteError::Link(acm_core::text!(
            "~/a はリンクのため書き込みません(リンク先を書き換えることになるため)",
            "acm does not write ~/a because it is a link (writing it would change what it points to)"
        )),
        WriteError::Stale("~/.claude/settings.json".into()),
        WriteError::StaleLaunch("claude".into()),
        WriteError::Parse(
            "~/.codex/config.toml".into(),
            acm_core::text!("TOML の形式が正しくありません", "it is not valid TOML"),
        ),
        WriteError::Unsupported(acm_core::text!("~/a はフォルダーです", "~/a is a folder")),
        WriteError::Io(acm_core::text!(
            "~/a を置き換えできませんでした",
            "Could not replace ~/a"
        )),
        WriteError::Verify("~/.claude/settings.json".into()),
        WriteError::Backup(acm_core::text!(
            "このバックアップは見つかりません",
            "This backup was not found"
        )),
        WriteError::Cli {
            code: "cli_failed",
            reason: acm_core::text!(
                "claude を実行しましたが(終了コード 1)、~/.claude/settings.json の enabledPlugins.demo@market が求めた状態になっていません",
                "Ran claude (exit code 1), but enabledPlugins.demo@market in ~/.claude/settings.json is not in the requested state"
            ),
            output: Some("could not change".into()),
            dir: DIR.into(),
        },
        WriteError::Cli {
            code: "cli_unexpected",
            reason: acm_core::text!(
                "claude の実行で、~/.claude/settings.json の enabledPlugins.demo@market 以外の設定も変わりました",
                "Running claude also changed settings in ~/.claude/settings.json other than enabledPlugins.demo@market"
            ),
            output: None,
            dir: DIR.into(),
        },
        WriteError::CliStart {
            code: "cli_not_found",
            reason: acm_core::text!(
                "CLI(claude)が見つかりません",
                "The claude CLI was not found"
            ),
        },
        WriteError::RollbackFailed {
            cause: WriteError::Io(acm_core::text!(
                "~/b を置き換えできませんでした",
                "Could not replace ~/b"
            ))
            .problem()
            .lines,
            left: vec!["~/a".into()],
            dir: DIR.into(),
        },
        WriteError::Refused {
            code: "not_restorable",
            reason: acm_core::text!(
                "公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)",
                "acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)"
            ),
            paths: Vec::new(),
        },
        WriteError::HasPlugins {
            reason: acm_core::text!(
                "Copilot は、導入済みのプラグインがある marketplace を外しませんでした: alpha",
                "Copilot did not remove the marketplace because plugins are installed from it: alpha"
            ),
            refused: Box::new(PluginsRefusal {
                plugins: vec!["alpha".into()],
                manual: "copilot plugin marketplace remove --force tools".into(),
            }),
            output: Some("Cannot remove marketplace".into()),
            dir: DIR.into(),
        },
    ]
}

#[test]
fn every_variant_has_english() {
    let all = samples();
    let mut seen: Vec<usize> = all.iter().map(variant_index).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen, (0..VARIANTS).collect::<Vec<_>>());
    for e in &all {
        let what = format!("{e:?}");
        assert_eq!(Describe::code(e), e.code());
        let p = e.problem();
        problem_in_english(&p, &what);
        // Each line is one complete sentence in both languages.
        for l in &p.lines {
            assert!(l.ja().ends_with('。'), "{what}: {}", l.ja());
            assert!(l.en().ends_with('.'), "{what}: {}", l.en());
        }
        // Display is the Japanese message.
        assert_eq!(e.to_string(), p.message().ja());
    }
}

/// The English of the fixed sentences, word for word.
#[test]
fn the_english_of_each_variant() {
    let cases: Vec<(WriteError, Vec<&str>, Option<&str>)> = vec![
        (
            WriteError::Denied("~/x".into()),
            vec!["acm does not write ~/x (it may hold credentials)."],
            None,
        ),
        (
            WriteError::Stale("~/x".into()),
            vec!["~/x changed after the plan was made."],
            Some("Check again."),
        ),
        (
            WriteError::StaleLaunch("claude".into()),
            vec!["The program the claude CLI runs changed after the plan was made."],
            Some("Check again."),
        ),
        (
            WriteError::Verify("~/x".into()),
            vec!["After writing, ~/x did not match the plan."],
            Some("acm put everything back."),
        ),
    ];
    for (e, lines, state) in cases {
        let p = e.problem();
        assert_eq!(english_lines(&p), lines, "{e:?}");
        assert_eq!(p.state.as_ref().map(Text::en), state, "{e:?}");
    }
    let p = samples()
        .into_iter()
        .find(|e| {
            matches!(
                e,
                WriteError::Cli {
                    output: Some(_),
                    ..
                }
            )
        })
        .unwrap()
        .problem();
    assert_eq!(
        p.message().en(),
        format!(
            "Ran claude (exit code 1), but enabledPlugins.demo@market in ~/.claude/settings.json is not in the requested state. acm has not undone anything. The settings from before the change are in {DIR}. CLI output: could not change"
        )
    );
    let p = samples()
        .into_iter()
        .find(|e| matches!(e, WriteError::RollbackFailed { .. }))
        .unwrap()
        .problem();
    assert_eq!(
        p.message().en(),
        format!(
            "The write failed. Could not replace ~/b. acm could not put some paths back (another program had changed them, or acm could not read or write them). Paths acm did not put back: ~/a. The files from before the change are in {DIR}."
        )
    );
}

// ---- real failures -----------------------------------------------------------------

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join(".claude").join("agents")).unwrap();
    Home {
        paths: Paths::from_home(&root),
        root,
        _tmp: tmp,
    }
}

fn change(path: PathBuf, before: Snap, after: Snap) -> Change {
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

fn plan_of(changes: Vec<Change>) -> Plan {
    Plan::new(
        PlanKind::Toggle,
        acm_core::text!("テスト", "Test"),
        None,
        Some(false),
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

fn x_off() -> ToggleSubject {
    ToggleSubject {
        asset_name: "x".into(),
        harnesses: vec![HarnessId::Claude],
        enabled: false,
    }
}

/// The checks before writing, as they really fail.
#[test]
fn refused_paths_read_in_english() {
    let h = home();
    let fs_ = SafeFs::new(&h.paths);
    let err = |p: &Path, link_ok: bool| {
        engine::check_path(&h.paths, &fs_, p, link_ok)
            .unwrap_err()
            .problem()
    };
    let p = err(&h.paths.claude_credentials(), false);
    assert_eq!(
        english_lines(&p),
        ["acm does not write ~/.claude/.credentials.json (it may hold credentials)."]
    );
    let p = err(Path::new("relative.json"), false);
    assert_eq!(
        english_lines(&p),
        ["relative.json is not an absolute path."]
    );

    // Through a link, and the link itself (junctions need no privilege).
    let real = h.root.join("real");
    let via = h.root.join("via");
    fs::create_dir_all(&real).unwrap();
    junction::create(&real, &via).unwrap();
    let p = err(&via.join("x.json"), false);
    assert_eq!(
        english_lines(&p),
        ["acm does not write ~/via/x.json because it is behind a link (the link: ~/via)."]
    );
    problem_in_english(&p, "behind a link");
    let p = err(&via, false);
    assert_eq!(
        english_lines(&p),
        [
            "acm does not write ~/via because it is a link (writing it would change what it points to)."
        ]
    );
    assert!(engine::check_path(&h.paths, &fs_, &via, true).is_ok());

    let p = engine::snap_of(&h.paths, &fs_, &real)
        .unwrap_err()
        .problem();
    assert_eq!(english_lines(&p), ["~/real is a folder."]);
}

/// Failures while applying: stale, a missing folder, a write that fails,
/// and a write whose paths cannot all be put back.
#[test]
fn failed_writes_read_in_english() {
    let h = home();
    let agents = h.root.join(".claude").join("agents");

    // Changed after the plan.
    let s = agents.join("s.md");
    fs::write(&s, b"new").unwrap();
    let plan = plan_of(vec![change(
        s.clone(),
        Snap::File(b"old".to_vec()),
        Snap::Absent,
    )]);
    let e = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(e.code(), "stale");
    let p = e.problem();
    assert_eq!(
        english_lines(&p),
        ["~/.claude/agents/s.md changed after the plan was made."]
    );
    assert_eq!(p.state.as_ref().map(Text::en), Some("Check again."));

    // A folder acm does not make (outside `~/.acm`).
    let missing = h.root.join("missing").join("x.md");
    let plan = plan_of(vec![change(
        missing,
        Snap::Absent,
        Snap::File(b"x".to_vec()),
    )]);
    let e = engine::apply(&h.paths, &plan, &Hooks::default()).unwrap_err();
    assert_eq!(e.code(), "unsupported");
    assert_eq!(
        english_lines(&e.problem()),
        ["The folder of ~/missing/x.md does not exist."]
    );

    // The last step of a write fails; nothing was touched.
    let f = agents.join("f.md");
    let plan = plan_of(vec![change(
        f.clone(),
        Snap::Absent,
        Snap::File(b"x".to_vec()),
    )]);
    let hooks = Hooks {
        fail_put: Some(Box::new(|_: &Path| true)),
        ..Hooks::default()
    };
    let e = engine::apply(&h.paths, &plan, &hooks).unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(
        english_lines(&e.problem()),
        ["Could not replace ~/.claude/agents/f.md."]
    );
    assert!(!f.exists());

    // The second write fails, and someone else changed the first meanwhile:
    // it is left as it is.
    let a = agents.join("a.md");
    let b = agents.join("b.md");
    let plan = plan_of(vec![
        change(a.clone(), Snap::Absent, Snap::File(b"a".to_vec())),
        change(b.clone(), Snap::Absent, Snap::File(b"b".to_vec())),
    ]);
    let other = a.clone();
    let hooks = Hooks {
        fail_put: Some(Box::new(|p: &Path| p.ends_with("b.md"))),
        before_rollback: Some(Box::new(move || fs::write(&other, b"other").unwrap())),
        ..Hooks::default()
    };
    let e = engine::apply(&h.paths, &plan, &hooks).unwrap_err();
    assert_eq!(e.code(), "rollback_failed", "{e}");
    let p = e.problem();
    problem_in_english(&p, "rollback");
    assert_eq!(
        english_lines(&p),
        [
            "The write failed.",
            "Could not replace ~/.claude/agents/b.md."
        ]
    );
    assert_eq!(p.left, ["~/.claude/agents/a.md"]);
    let dir = format!("~/.acm/backups/{}", plan.backup_id);
    assert_eq!(p.backup.as_ref().unwrap().dir, dir);
    let m = p.message();
    assert!(m.ja().contains(&dir) && m.en().contains(&dir), "{m:?}");
    assert!(
        m.en()
            .contains("Paths acm did not put back: ~/.claude/agents/a.md."),
        "{}",
        m.en()
    );
}

/// What the screen shows instead of a diff.
#[test]
fn file_summaries_read_in_english() {
    let h = home();
    let agents = h.root.join(".claude").join("agents");
    let target = h.root.join("target");
    let link = Snap::Link {
        target: target.clone(),
        kind: LinkKind::Junction,
    };
    let mut unreadable = change(
        h.paths.claude_settings(),
        Snap::File(b"{ not json".to_vec()),
        Snap::File(b"{}".to_vec()),
    );
    unreadable.format = Format::Json;
    unreadable.role = Role::Config;
    let plan = plan_of(vec![
        change(
            agents.join("one.md"),
            Snap::Absent,
            Snap::File(b"x".to_vec()),
        ),
        change(
            agents.join("two.md"),
            Snap::Absent,
            Snap::File(b"xy".to_vec()),
        ),
        change(
            agents.join("gone.md"),
            Snap::File(b"x".to_vec()),
            Snap::Absent,
        ),
        change(
            agents.join("gone3.md"),
            Snap::File(b"abc".to_vec()),
            Snap::Absent,
        ),
        change(agents.join("new-link"), Snap::Absent, link.clone()),
        change(agents.join("old-link"), link, Snap::Absent),
        unreadable,
    ]);
    let v = display::view(&h.paths, &plan);
    let got: Vec<(&str, &str)> = v
        .files
        .iter()
        .map(|f| {
            let s = f.summary.as_ref().expect("a summary");
            english(s, &f.path);
            (s.ja(), s.en())
        })
        .collect();
    assert_eq!(
        got,
        [
            ("1 バイトのファイルにします", "Writes a file of 1 byte"),
            ("2 バイトのファイルにします", "Writes a file of 2 bytes"),
            ("1 バイトのファイルを消します", "Deletes a file of 1 byte"),
            ("3 バイトのファイルを消します", "Deletes a file of 3 bytes"),
            (
                "リンクを作ります(リンク先 ~/target)",
                "Creates a link (to ~/target)"
            ),
            (
                "リンクだけを外します(リンク先 ~/target はそのまま)",
                "Removes the link only (what it points to, ~/target, stays as it is)"
            ),
            (
                "内容を読めないため、差分は出せません",
                "acm cannot read the contents, so it shows no diff"
            ),
        ]
    );
}

// ---- backups, titles and manifest.json ------------------------------------------

/// `manifest.json` as the versions before `subject` read it (a copy of their
/// definitions, frozen: the current `PlanKind` and `Role` would accept what
/// those versions refuse). A manifest they cannot read drops out of their
/// list.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OldManifest {
    version: u32,
    id: String,
    created_at: String,
    kind: OldPlanKind,
    title: String,
    asset_id: Option<String>,
    status: String,
    entries: Vec<OldEntry>,
    #[serde(default)]
    commands: Vec<String>,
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
    link_kind: Option<LinkKind>,
    before_digest: String,
    after_digest: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)]
enum OldPlanKind {
    Toggle,
    Restore,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)]
enum OldRole {
    Config,
    File,
    Stash,
    Ledger,
}

fn manifest_value(paths: &Paths, id: &str) -> serde_json::Value {
    let text = fs::read(paths.backups_dir().join(id).join("manifest.json")).unwrap();
    serde_json::from_slice(&text).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// A switch, its restore and the restore of that: each backup keeps its
/// subject and its Japanese title, the titles read in English, and a
/// restore of a restore counts instead of nesting.
#[test]
fn backups_keep_their_subject_and_title() {
    let h = home();
    let file = h.root.join(".claude").join("agents").join("x.md");
    let plan = plan_of(vec![change(
        file.clone(),
        Snap::Absent,
        Snap::File(b"x".to_vec()),
    )])
    .with_subject(Subject::Toggle(x_off()));
    assert_eq!(plan.title.en(), "Disable “x” in Claude Code");
    engine::apply(&h.paths, &plan, &Hooks::default()).unwrap();

    // On disk: the subject and the Japanese title; no temporary file left.
    let id = plan.backup_id.clone();
    let v = manifest_value(&h.paths, &id);
    assert_eq!(v["title"], "「x」を Claude Code で無効にする");
    assert_eq!(v["subject"]["type"], "toggle");
    assert_eq!(v["subject"]["assetName"], "x");
    assert_eq!(v["version"], 1);
    assert_eq!(names(&h.paths.backups_dir().join(&id)), ["manifest.json"]);
    // An older acm still lists it, with the same title.
    let old: OldManifest = serde_json::from_value(v).unwrap();
    assert_eq!(old.title, "「x」を Claude Code で無効にする");
    assert_eq!(old.status, "applied");

    let list = engine::list_backups(&h.paths);
    assert_eq!(list.len(), 1);
    let t = engine::backup_title(&list[0]);
    assert_eq!(t.ja(), "「x」を Claude Code で無効にする");
    assert_eq!(t.en(), "Disable “x” in Claude Code");

    // Changed after acm wrote it: the restore says what it loses.
    fs::write(&file, b"changed").unwrap();
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    assert_eq!(
        r.title.ja(),
        "バックアップから戻す: 「x」を Claude Code で無効にする"
    );
    assert_eq!(
        r.title.en(),
        "Restore from backup: Disable “x” in Claude Code"
    );
    assert_eq!(
        r.subject,
        Some(Subject::Restore {
            of_id: Some(id.clone()),
            base: Some(x_off()),
            depth: 1,
            legacy_title: None,
            update_base: None,
        })
    );
    let w = r.changes[0].warning.as_ref().unwrap();
    english(w, "warning");
    assert_eq!(
        w.en(),
        "It has changed since acm wrote it. Restoring it also undoes those later changes"
    );
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    assert!(!file.exists());
    let v = manifest_value(&h.paths, &r.backup_id);
    assert_eq!(
        v["title"],
        "バックアップから戻す: 「x」を Claude Code で無効にする"
    );
    assert_eq!(v["subject"]["type"], "restore");
    assert_eq!(v["subject"]["depth"], 1);
    assert!(serde_json::from_value::<OldManifest>(v).is_ok());

    // The restore of the restore.
    let rr = engine::plan_restore(&h.paths, &r.backup_id).unwrap();
    assert_eq!(
        rr.title.ja(),
        "バックアップから戻す(×2): 「x」を Claude Code で無効にする"
    );
    assert_eq!(
        rr.title.en(),
        "Restore from backup (×2): Disable “x” in Claude Code"
    );

    // Nothing left to restore, and a backup that is not there.
    let e = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert_eq!(
        english_lines(&e.problem()),
        ["Everything is as it was at this backup, so there is nothing to restore."]
    );
    let e = engine::plan_restore(&h.paths, "20260101-000000-000000").unwrap_err();
    assert_eq!(english_lines(&e.problem()), ["This backup was not found."]);
}

/// Writes a manifest the way the versions before `subject` did.
fn old_manifest(
    paths: &Paths,
    id: &str,
    title: &str,
    subject: Option<serde_json::Value>,
    file: &Path,
) {
    let dir = paths.backups_dir().join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut v = serde_json::json!({
        "version": 1,
        "id": id,
        "createdAt": "2026-01-01T00:00:00Z",
        "kind": "toggle",
        "title": title,
        "status": "applied",
        "entries": [{
            "path": file,
            "role": "file",
            "before": "absent",
            "beforeDigest": Snap::Absent.digest(),
            "afterDigest": Snap::File(b"x".to_vec()).digest(),
        }],
    });
    if let Some(s) = subject {
        v["subject"] = s;
    }
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&v).unwrap(),
    )
    .unwrap();
}

/// Backups written before `subject`: the two shapes of title acm wrote read
/// in English, any other stays as it was written, and a subject this
/// version does not know never drops a backup from the list.
#[test]
fn old_manifests_read_with_english_titles() {
    let h = home();
    let file = h.root.join(".claude").join("agents").join("x.md");
    fs::write(&file, b"x").unwrap();
    let cases: Vec<(&str, &str, Option<serde_json::Value>, &str, &str)> = vec![
        (
            "20260101-000000-000001",
            "「x」を Claude Code で無効にする",
            None,
            "Disable “x” in Claude Code",
            "Restore from backup: Disable “x” in Claude Code",
        ),
        (
            "20260101-000000-000002",
            "バックアップから戻す: バックアップから戻す: 「x」を Claude Code・Codex で有効にする",
            None,
            "Restore from backup (×2): Enable “x” in Claude Code, Codex",
            "Restore from backup (×3): Enable “x” in Claude Code, Codex",
        ),
        (
            "20260101-000000-000003",
            "手で書いた題名",
            None,
            "手で書いた題名",
            "Restore from backup: 手で書いた題名",
        ),
        (
            "20260101-000000-000004",
            "「x」を Codex で有効にする",
            Some(serde_json::json!({"type": "future", "what": 1})),
            "Enable “x” in Codex",
            "Restore from backup: Enable “x” in Codex",
        ),
        (
            "20260101-000000-000005",
            "「x」を Codex で有効にする",
            Some(serde_json::json!({"type": "toggle", "assetName": 3})),
            "Enable “x” in Codex",
            "Restore from backup: Enable “x” in Codex",
        ),
    ];
    for (id, title, subject, _, _) in &cases {
        old_manifest(&h.paths, id, title, subject.clone(), &file);
    }
    let list = engine::list_backups(&h.paths);
    assert_eq!(list.len(), cases.len(), "every backup is listed");
    for (id, title, _, en, restore_en) in &cases {
        let m = list.iter().find(|m| m.id == *id).unwrap();
        assert_eq!(m.subject, None, "{id}");
        assert_eq!(m.title, *title);
        assert_eq!(engine::backup_title(m).en(), *en, "{id}");
        let r = engine::plan_restore(&h.paths, id).unwrap();
        assert_eq!(r.title.en(), *restore_en, "{id}");
        assert!(matches!(r.subject, Some(Subject::Restore { .. })), "{id}");
    }
    // The shape acm writes now for a restore of more than one level.
    let m = list
        .iter()
        .find(|m| m.id == "20260101-000000-000002")
        .unwrap();
    assert_eq!(
        engine::backup_title(m).ja(),
        "バックアップから戻す(×2): 「x」を Claude Code・Codex で有効にする"
    );
    // A title of neither shape keeps its words in both languages.
    let m = list
        .iter()
        .find(|m| m.id == "20260101-000000-000003")
        .unwrap();
    let t = engine::backup_title(m);
    assert_eq!((t.ja(), t.en()), ("手で書いた題名", "手で書いた題名"));
    let r = engine::plan_restore(&h.paths, &m.id).unwrap();
    assert_eq!(
        r.subject,
        Some(Subject::Restore {
            of_id: Some(m.id.clone()),
            base: None,
            depth: 1,
            legacy_title: Some("手で書いた題名".into()),
            update_base: None,
        })
    );
}

// ---- external CLIs --------------------------------------------------------------------

struct CliEnv {
    _fx: fixture::Fixture,
    stub: PathBuf,
    paths: Paths,
}

/// The fixture with the stand-in CLIs on its CLI path, and Claude Code
/// plugins whose names drive the stand-in (see `tests/cli_stub/stub.js`).
fn cli_env() -> CliEnv {
    let fx = fixture::build();
    let stub = fx.home.join("stub-bin");
    let path = cli_stub::install(&stub);
    let paths = fx.paths.clone().with_cli_path(path);
    let file = paths.claude_installed_plugins();
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.claude_settings()).unwrap()).unwrap();
    for name in ["noop", "extra", "fail"] {
        let install = fx
            .home
            .join(".claude/plugins/cache/market")
            .join(name)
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
    CliEnv {
        _fx: fx,
        stub,
        paths,
    }
}

fn plugin_plan(paths: &Paths, name: &str, on: bool) -> Plan {
    let r = scan::scan(paths);
    let a = r
        .assets
        .iter()
        .find(|a| a.kind == Kind::Plugin && a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}"));
    toggle::plan_toggle(
        paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: None,
        },
    )
    .unwrap()
}

fn quick() -> Hooks {
    Hooks {
        cli_timeout: Some(Duration::from_secs(20)),
        ..Hooks::default()
    }
}

/// A CLI that ends without the state asked for: the reason (with or
/// without its exit code), what acm did, where the backup is and what the
/// CLI printed, in English.
#[test]
fn cli_failures_read_in_english() {
    let e = cli_env();
    for (name, code, line) in [
        (
            "noop",
            "cli_failed",
            "Ran claude, but enabledPlugins.noop@market in ~/.claude/settings.json is not in the requested state.",
        ),
        (
            "fail",
            "cli_failed",
            "Ran claude (exit code 1), but enabledPlugins.fail@market in ~/.claude/settings.json is not in the requested state.",
        ),
        (
            "extra",
            "cli_unexpected",
            "Running claude also changed settings in ~/.claude/settings.json other than enabledPlugins.extra@market.",
        ),
    ] {
        let p = plugin_plan(&e.paths, name, false);
        let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
        assert_eq!(err.code(), code, "{name}: {err}");
        let pr = err.problem();
        problem_in_english(&pr, name);
        assert_eq!(english_lines(&pr), [line], "{name}");
        assert_eq!(
            pr.state.as_ref().map(Text::en),
            Some("acm has not undone anything.")
        );
        let dir = format!("~/.acm/backups/{}", p.backup_id);
        assert_eq!(pr.backup.as_ref().unwrap().dir, dir);
        let m = pr.message();
        assert!(m.en().contains(&dir), "{}", m.en());
        if let Some(o) = &pr.cli_output {
            assert!(m.en().ends_with(&format!("CLI output: {o}")), "{}", m.en());
            assert!(m.ja().ends_with(&format!("CLI の出力: {o}")), "{}", m.ja());
        }
    }
}

/// What the command name runs changed after the plan: stale, in English.
#[test]
fn a_changed_launch_reads_in_english() {
    let e = cli_env();
    let p = plugin_plan(&e.paths, "demo", false);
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
    let pr = err.problem();
    assert_eq!(
        english_lines(&pr),
        ["The program the claude CLI runs changed after the plan was made."]
    );
    assert_eq!(pr.state.as_ref().map(Text::en), Some("Check again."));
}

/// The CLI can no longer start after the plan (its shim is not one acm can
/// read, or it is gone): nothing was run, and the reason (`cli.rs`'s
/// sentence) reads in English along the real path.
#[test]
fn a_cli_that_cannot_start_reads_in_english() {
    let e = cli_env();
    let p = plugin_plan(&e.paths, "demo", false);
    let shim = e.stub.join("claude.cmd");

    fs::write(&shim, "@echo off\r\necho hello\r\n").unwrap();
    let err = engine::apply(&e.paths, &p, &quick()).unwrap_err();
    assert_eq!(err.code(), "cli_unsupported", "{err}");
    let pr = err.problem();
    problem_in_english(&pr, "unsupported");
    let line = english_lines(&pr)[0];
    assert!(line.starts_with("acm cannot tell how to start ~"), "{line}");
    assert_eq!(pr.state.as_ref().map(Text::en), Some("Nothing was run."));

    // Only the stand-ins' folder, so no other `claude` can be found.
    fs::remove_file(&shim).unwrap();
    let only_stub = e
        .paths
        .clone()
        .with_cli_path(e.stub.clone().into_os_string());
    let err = engine::apply(&only_stub, &p, &quick()).unwrap_err();
    assert_eq!(err.code(), "cli_not_found", "{err}");
    let pr = err.problem();
    problem_in_english(&pr, "not found");
    assert_eq!(english_lines(&pr), ["The CLI was not found: claude."]);
    assert_eq!(pr.state.as_ref().map(Text::en), Some("Nothing was run."));
}

/// A plan that mixes a command with file edits, and the note of a restore
/// of a CLI switch.
#[test]
fn cli_refusals_and_notes_read_in_english() {
    let e = cli_env();
    let mut p = plugin_plan(&e.paths, "demo", false);
    let mut extra = p.changes[0].clone();
    extra.path = e.paths.copilot_settings();
    p.changes.push(extra);
    let err = engine::check_mixed(&p.changes, &p.commands).unwrap_err();
    assert_eq!(
        english_lines(&err.problem()),
        ["acm does not apply this plan because it mixes running a CLI with rewriting files."]
    );

    let p = plugin_plan(&e.paths, "demo", false);
    engine::apply(&e.paths, &p, &quick()).unwrap();
    let r = engine::plan_restore(&e.paths, &p.backup_id).unwrap();
    assert_eq!(r.notes.len(), 1);
    english(&r.notes[0], "note");
    assert_eq!(
        r.notes[0].en(),
        "This backup is from a switch made by the official CLI (claude). The restore does not use it: it writes the settings files back directly, so the CLI’s own records may disagree"
    );
}
