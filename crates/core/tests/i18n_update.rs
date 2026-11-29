//! The English of the updates (P5): every [`UpdateError`] and the writes'
//! new [`WriteError::Refused`] read in English, every sentence of
//! `acm_core::text::update` has both languages and no date in it, the
//! commands for the person run in PowerShell, and the confirmation
//! screen's part of an update plan (`UpdatePlanView`) has the shape of
//! `ui/src/lib/types.ts`, with the lock file's three values shown. Nothing
//! here touches the real profile: every path is under a temp dir.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use acm_core::model::{HarnessId, Scope, UpdateCode, UpdateMethod};
use acm_core::paths::Paths;
use acm_core::text::update::{
    already_latest, check_problem, git_plan, git_restore, manual, network, note, reason,
    upstream_changed,
};
use acm_core::text::{Describe, Problem, Text, has_japanese};
use acm_core::update::git::ConfigName;
use acm_core::update::plugins::{PluginBrings, PluginPlanInfo};
use acm_core::update::{
    CommitInfo, Commits, FolderInfo, GitPlanInfo, NetworkUse, UndoScope, UpdateError,
    UpdatePlanInfo,
};
use acm_core::write::display;
use acm_core::write::engine::{Change, Format, Plan, PlanKind, Role, Snap, WriteError};
use serde_json::{Value, json};

/// The names of the screen's buttons (`ui/src/lib/i18n.svelte.ts`), which
/// no server sentence names (`docs/PLAN.md`).
const BUTTONS_JA: [&str; 6] = [
    "更新を確認",
    "更新する",
    "git で更新する",
    "CLI で更新する",
    "プラグインを開く",
    "元に戻す",
];
const BUTTONS_EN: [&str; 6] = [
    "Check for updates",
    "Update with git",
    "Update with the CLI",
    "Open the plugin",
    "Undo",
    "Restore from backup",
];

/// Both languages are there, the English holds no Japanese, nothing of a
/// template is left, and no button is named.
fn english(t: &Text, what: &str) {
    assert!(!t.ja().is_empty(), "{what}: no Japanese ({t:?})");
    assert!(!t.en().is_empty(), "{what}: no English ({t:?})");
    assert!(!has_japanese(t.en()), "{what}: {}", t.en());
    assert!(
        has_japanese(t.ja()),
        "{what}: the Japanese is not Japanese: {}",
        t.ja()
    );
    for s in [t.ja(), t.en()] {
        assert!(!s.contains('{') && !s.contains('}'), "{what}: {s}");
        assert!(
            !s.contains('\'') && !s.contains('"'),
            "{what}: straight quotes in {s}"
        );
    }
    for b in BUTTONS_EN {
        assert!(
            !t.en().contains(b),
            "{what}: names the button {b}: {}",
            t.en()
        );
    }
    for b in BUTTONS_JA {
        // 「更新する」 is also the verb; only the quoted button is a name.
        assert!(!t.ja().contains(&format!("「{b}」")), "{what}: {}", t.ja());
    }
}

/// A clause shown next to an asset or in a list: no end of its own.
fn clause(t: &Text, what: &str) {
    english(t, what);
    assert!(!t.ja().ends_with('。'), "{what}: {}", t.ja());
    assert!(!t.en().ends_with('.'), "{what}: {}", t.en());
}

/// Every part of a problem has its English, and its lines are sentences.
fn problem_in_english(p: &Problem, what: &str) {
    assert!(!p.lines.is_empty(), "{what}: no lines");
    for l in &p.lines {
        english(l, what);
        assert!(l.ja().ends_with('。'), "{what}: {}", l.ja());
        assert!(l.en().ends_with('.'), "{what}: {}", l.en());
    }
    if let Some(s) = &p.state {
        english(s, what);
    }
    let m = p.message();
    assert!(!has_japanese(m.en()), "{what}: {}", m.en());
}

// ---- every variant ---------------------------------------------------------------

/// The variant's number; no wildcard, so a new variant fails to compile here
/// until it has a sample.
fn variant_index(e: &UpdateError) -> usize {
    match e {
        UpdateError::NotFound => 0,
        UpdateError::Refused { .. } => 1,
        UpdateError::RateLimited { .. } => 2,
        UpdateError::Write(_) => 3,
    }
}

fn samples() -> Vec<UpdateError> {
    let mut v = vec![
        UpdateError::NotFound,
        UpdateError::RateLimited { until: None },
        UpdateError::RateLimited {
            until: Some("2026-11-29T10:15:00Z".into()),
        },
        UpdateError::Write(WriteError::Refused {
            code: UpdateCode::NotRestorable.as_str(),
            reason: reason::codex_plugin(),
            paths: Vec::new(),
        }),
        UpdateError::Write(WriteError::Stale("~/.agents/.skill-lock.json".into())),
        UpdateError::Refused {
            code: UpdateCode::GitDirty,
            lines: vec![check_problem(UpdateMethod::Git, "git_dirty")],
            paths: vec!["skills/pdf/SKILL.md".into(), "README.md".into()],
        },
        UpdateError::refused(UpdateCode::UpstreamChanged, upstream_changed()),
    ];
    // One refusal per code, with its own sentence.
    for c in UpdateCode::ALL {
        v.push(UpdateError::refused(
            c,
            check_problem(UpdateMethod::SkillLock, c.as_str()),
        ));
    }
    v
}

#[test]
fn every_update_error_has_english() {
    let all = samples();
    let seen: BTreeSet<usize> = all.iter().map(variant_index).collect();
    assert_eq!(seen.len(), 4, "a variant has no sample");
    for e in &all {
        let what = format!("{e:?}");
        problem_in_english(&e.problem(), &what);
        // Display is the Japanese message (logs and tests).
        assert_eq!(e.to_string(), e.problem().message().ja(), "{what}");
    }
    // The codes on the wire.
    let codes: BTreeSet<&str> = all.iter().map(|e| Describe::code(e)).collect();
    for c in UpdateCode::ALL {
        assert!(codes.contains(c.as_str()), "{c:?}");
    }
    assert!(codes.contains("not_found") && codes.contains("stale"));
}

#[test]
fn the_english_of_each_variant() {
    let rate = UpdateError::RateLimited {
        until: Some("2026-11-29T10:15:00Z".into()),
    }
    .problem();
    assert_eq!(
        rate.lines[0].en(),
        "GitHub’s rate limit is used up, so acm does not ask GitHub for a while."
    );
    // The time is a field of its own, not a part of the sentence.
    assert!(!rate.message().en().contains("10:15"), "{rate:?}");
    let restore = UpdateError::Write(WriteError::Refused {
        code: UpdateCode::NotRestorable.as_str(),
        reason: acm_core::text!(
            "公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)",
            "acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)"
        ),
        paths: Vec::new(),
    });
    assert_eq!(Describe::code(&restore), "not_restorable");
    assert_eq!(
        restore.problem().message().en(),
        "acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)."
    );
    let dirty = UpdateError::Refused {
        code: UpdateCode::GitDirty,
        lines: vec![check_problem(UpdateMethod::Git, "git_dirty")],
        paths: vec!["a.md".into(), "b/c.md".into()],
    };
    assert_eq!(
        dirty.problem().message().en(),
        "Tracked files have uncommitted changes. The files concerned: a.md, b/c.md."
    );
    let skill = UpdateError::refused(
        UpdateCode::NotUpdatable,
        acm_core::text!(
            "新しい版では skill の名前が「{old}」から「{new}」に変わるため、acm では更新できません",
            "acm cannot update it because the new version renames the skill from “{old}” to “{new}”",
            old = "pdf",
            new = "pdf-tools",
        ),
    );
    assert_eq!(
        skill.problem().message().en(),
        "acm cannot update it because the new version renames the skill from “pdf” to “pdf-tools”."
    );
    assert_eq!(
        skill.problem().message().ja(),
        "新しい版では skill の名前が「pdf」から「pdf-tools」に変わるため、acm では更新できません。"
    );
}

// ---- the sentences of text::update ----------------------------------------------

fn reasons() -> Vec<(&'static str, Text)> {
    vec![
        ("lock_version", reason::lock_version()),
        ("lock_not_github", reason::lock_not_github()),
        ("lock_no_hash", reason::lock_no_hash()),
        ("lock_no_skill_path", reason::lock_no_skill_path()),
        ("lock_root_skill", reason::lock_root_skill()),
        ("lock_bad_ref", reason::lock_bad_ref()),
        (
            "lock_two_files",
            reason::lock_two_files(
                "~/.local/state/skills/.skill-lock.json",
                "~/.agents/.skill-lock.json",
            ),
        ),
        ("lock_copy", reason::lock_copy()),
        ("lock_renamed", reason::lock_renamed()),
        ("lock_folder_git", reason::lock_folder_git()),
        (
            "git_toplevel_holds",
            reason::git_toplevel_holds("~/.claude"),
        ),
        ("git_also_in_lock", reason::git_also_in_lock()),
        ("git_head_unreadable", reason::git_head_unreadable()),
        ("git_reftable", reason::git_reftable()),
        ("git_partial", reason::git_partial()),
        ("git_path_not_unicode", reason::git_path_not_unicode()),
        ("codex_plugin", reason::codex_plugin()),
        ("opencode_plugin", reason::opencode_plugin()),
        ("copilot_direct", reason::copilot_direct()),
        (
            "plugin_scope project",
            reason::plugin_scope(Scope::Project).unwrap(),
        ),
        (
            "plugin_scope local",
            reason::plugin_scope(Scope::Local).unwrap(),
        ),
        (
            "plugin_cli_missing",
            reason::plugin_cli_missing("Claude Code", "claude"),
        ),
        (
            "plugin_cli_moved",
            reason::plugin_cli_moved("CLAUDE_CONFIG_DIR", "claude"),
        ),
        ("plugin_bad_key", reason::plugin_bad_key()),
        ("via_plugin", reason::via_plugin()),
        ("stashed", reason::stashed()),
    ]
}

fn notes() -> Vec<(&'static str, Text)> {
    vec![
        ("network github 1", network::github(1)),
        ("network github n", network::github(12)),
        ("network git", network::git(Some("github.com"))),
        ("network git none", network::git(None)),
        ("network git_local", network::git_local()),
        ("network local_copy", network::local_copy()),
        ("note plugin_copy_differs", note::plugin_copy_differs()),
        ("note plugin_copy_same", note::plugin_copy_same()),
        ("note plugin_no_way", note::plugin_no_way()),
        ("upstream_changed", upstream_changed()),
    ]
}

#[test]
fn every_sentence_has_its_english() {
    let mut english_seen = BTreeSet::new();
    for (what, t) in reasons().iter().chain(&notes()) {
        clause(t, what);
        assert!(
            english_seen.insert(t.en().to_string()),
            "{what}: said twice"
        );
    }
    // A reason can be the line of a problem (a plan acm does not make),
    // with its end.
    for (what, t) in reasons() {
        let e = UpdateError::not_updatable(t);
        problem_in_english(&e.problem(), what);
    }
    assert!(reason::plugin_scope(Scope::User).is_none());
}

/// The sentences of a git update's plan, its confirmation and its result
/// (P5c), each said once.
fn git_plan_sentences() -> Vec<(String, Text)> {
    let list = git_plan::names(&["a.sh".into(), "b.sh".into()]);
    let mut v: Vec<(String, Text)> = vec![
        ("already_latest".into(), already_latest()),
        ("path_too_long".into(), git_plan::path_too_long()),
        ("not_in_tree".into(), git_plan::not_in_tree()),
        ("name_not_unicode".into(), git_plan::name_not_unicode()),
        (
            "toplevel_holds".into(),
            git_plan::toplevel_holds("~/src/tools/.agents"),
        ),
        (
            "case_only".into(),
            git_plan::case_only("a/README.md", "a/readme.md"),
        ),
        ("through_links".into(), git_plan::through_links()),
        ("no_hooks_folder".into(), git_plan::no_hooks_folder()),
        (
            "rewrites_link_target".into(),
            git_plan::rewrites_link_target("~/src/tools"),
        ),
        ("fetched".into(), git_plan::fetched()),
        ("fetched_what".into(), git_plan::fetched_what()),
        ("hooks".into(), git_plan::hooks(&list)),
        ("config".into(), git_plan::config(&list)),
        (
            "renamed".into(),
            git_plan::renamed("~/src/tools/skills/a/SKILL.md", "a", "b"),
        ),
        (
            "removes_skill".into(),
            git_plan::removes_skill("~/src/tools/skills/a/SKILL.md"),
        ),
        ("gains_exec".into(), git_plan::gains_exec(&list)),
        ("loses_exec".into(), git_plan::loses_exec(&list)),
        ("more_executables 1".into(), git_plan::more_executables(1)),
        ("more_executables n".into(), git_plan::more_executables(3)),
        (
            "untracked_in_the_way".into(),
            git_plan::untracked_in_the_way(&list),
        ),
        ("unreadable".into(), git_plan::unreadable("~/src/tools")),
        ("merge_blocked".into(), git_plan::merge_blocked()),
        (
            "command_failed_unchanged".into(),
            git_plan::command_failed_unchanged(1),
        ),
        (
            "command_failed_moved".into(),
            git_plan::command_failed_moved(128, "~/src/tools", "abc1234"),
        ),
        (
            "head_elsewhere".into(),
            git_plan::head_elsewhere("~/src/tools", "abc1234", "def5678"),
        ),
        (
            "branch_elsewhere".into(),
            git_plan::branch_elsewhere("~/src/tools", "main"),
        ),
        ("left_partway".into(), git_plan::left_partway("~/src/tools")),
        ("dirty_after 1".into(), git_plan::dirty_after(1)),
        ("dirty_after n".into(), git_plan::dirty_after(2)),
        ("not_a_plan_of_acm".into(), git_plan::not_a_plan_of_acm()),
        ("reset_blocked".into(), git_plan::reset_blocked()),
        // Its restore: the undo, and the update again.
        ("restore no_record".into(), git_restore::no_record()),
        (
            "restore tree_gone".into(),
            git_restore::tree_gone("~/src/tools"),
        ),
        ("restore locked".into(), git_restore::locked()),
        (
            "restore other_branch".into(),
            git_restore::other_branch("~/src/tools", "main"),
        ),
        (
            "restore commits_after".into(),
            git_restore::commits_after("abc1234"),
        ),
        (
            "restore moved".into(),
            git_restore::moved("~/src/tools", "abc1234", "def5678"),
        ),
        (
            "restore commit_gone".into(),
            git_restore::commit_gone("abc1234"),
        ),
        (
            "restore not_in_history".into(),
            git_restore::not_in_history(),
        ),
        ("restore dirty_undo".into(), git_restore::dirty_undo()),
        ("restore touched".into(), git_restore::touched()),
        ("restore dirty_redo".into(), git_restore::dirty_redo()),
        ("restore in_the_way".into(), git_restore::in_the_way()),
        ("restore lfs".into(), git_restore::lfs()),
        ("restore filter".into(), git_restore::filter()),
        (
            "restore toplevel_holds".into(),
            git_restore::toplevel_holds("~/src/tools/.agents"),
        ),
        ("restore through_links".into(), git_restore::through_links()),
        (
            "restore undo_moves".into(),
            git_restore::undo_moves("main", "def5678", "abc1234"),
        ),
        (
            "restore redo_moves".into(),
            git_restore::redo_moves("main", "abc1234", "def5678"),
        ),
        ("restore files".into(), git_restore::files(&list)),
        ("restore others_stay".into(), git_restore::others_stay()),
    ];
    for c in UpdateCode::ALL {
        if let Some(t) = git_plan::refused(c) {
            v.push((format!("refused {c:?}"), t));
        }
    }
    v
}

#[test]
fn the_sentences_of_a_git_update() {
    let mut seen = BTreeSet::new();
    let all = git_plan_sentences();
    assert!(all.len() > 30, "{}", all.len());
    for (what, t) in &all {
        english(t, what);
        assert!(seen.insert(t.en().to_string()), "{what}: said twice");
        // Each can be the line of a problem, with its end.
        problem_in_english(&UpdateError::not_updatable(t.clone()).problem(), what);
    }
    // A list says how many it left out, in both languages.
    let many: Vec<String> = (0..12).map(|i| format!("f{i}.sh")).collect();
    let t = git_plan::names(&many);
    assert!(t.en().ends_with("f9.sh and 2 more"), "{}", t.en());
    assert!(t.ja().ends_with("f9.sh ほか 2 件"), "{}", t.ja());
    // Names from a repository are cut to one line.
    let t = git_plan::renamed("~/x", "a\nb\u{202E}", "c");
    assert!(!t.en().contains('\n') && !t.en().contains('\u{202E}'));
}

#[test]
fn every_stored_code_reads_as_a_problem() {
    let methods = [
        UpdateMethod::SkillLock,
        UpdateMethod::Git,
        UpdateMethod::ClaudePlugin,
        UpdateMethod::CopilotPlugin,
    ];
    for m in methods {
        let mut seen = BTreeSet::new();
        for code in UpdateCode::ALL
            .iter()
            .map(|c| c.as_str())
            .chain(["not_found", "a_code_of_a_newer_acm"])
        {
            let t = check_problem(m, code);
            clause(&t, &format!("{m:?} {code}"));
            assert!(seen.insert(t.en().to_string()), "{m:?} {code}: {}", t.en());
        }
    }
    assert_eq!(
        check_problem(UpdateMethod::SkillLock, "fetch_failed").en(),
        "Could not connect to GitHub"
    );
    assert_eq!(
        check_problem(UpdateMethod::Git, "fetch_failed").en(),
        "git could not connect to the remote"
    );
    assert_eq!(
        check_problem(UpdateMethod::SkillLock, "rate_limited").ja(),
        "GitHub の回数の上限に達しています"
    );
}

/// Every Rust file of the server side (core and app).
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Dates and times travel as ISO fields and the screen writes them: no
/// sentence of the server has a place for one (`docs/PLAN.md`, decision
/// P2 of the updates).
#[test]
fn no_sentence_holds_a_date() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf();
    let mut files = Vec::new();
    sources(&root.join("crates/core/src"), &mut files);
    sources(&root.join("crates/app/src"), &mut files);
    assert!(files.len() > 20, "{files:?}");
    let mut found = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (i, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for p in ["{date}", "{time}", "{when}", "{until}"] {
                if line.contains(p) {
                    found.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

// ---- the commands for the person --------------------------------------------------

#[test]
fn manual_commands_run_in_powershell() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = home.join("src").join("my skills");
    let c = manual::git(&home, &repo);
    assert_eq!(c, r#"git -C "$HOME\src\my skills" pull --ff-only"#);
    assert!(!c.contains('~'));
    // The home itself, and a folder outside it as it is.
    assert_eq!(
        manual::git(&home, &home),
        r#"git -C "$HOME" pull --ff-only"#
    );
    let outside = tmp.path().join("r$x");
    let c = manual::git(&home, &outside);
    assert!(
        c.starts_with("git -C \"") && c.ends_with(r#"r`$x" pull --ff-only"#),
        "{c}"
    );
    assert!(!c.contains("$HOME") && !c.contains('/'), "{c}");
    // Arguments that are not plain names are quoted.
    assert_eq!(manual::skill_lock("pdf"), "npx skills update pdf -g");
    assert_eq!(manual::skill_lock("a b"), "npx skills update 'a b' -g");
    assert_eq!(manual::skill_lock("o’k"), "npx skills update 'o’’k' -g");
    assert_eq!(manual::arg("@splat"), "'@splat'");
    assert_eq!(manual::arg("x;rm"), "'x;rm'");
    assert_eq!(
        manual::claude_plugin("demo@market"),
        "claude plugin update demo@market --scope user"
    );
    assert_eq!(
        manual::copilot_plugin("demo@market"),
        "copilot plugin update demo@market"
    );
}

// ---- the confirmation screen's part of an update plan ------------------------------

/// Sample sentences of a plan (the lock-file skills write their own).
fn file_list() -> Text {
    acm_core::text!("取得元のファイル一覧", "The file list of the source")
}

fn changed_files() -> Text {
    acm_core::text!("変わったファイル", "The files that changed")
}

fn no_skills_cli() -> Text {
    acm_core::text!(
        "skills CLI を同時に動かさないでください",
        "Do not run the skills CLI at the same time"
    )
}

fn overwrites_local() -> Text {
    acm_core::text!(
        "手元で変えたファイルを上書きします",
        "acm overwrites files changed here"
    )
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

fn bytes(s: &str) -> Snap {
    Snap::File(s.as_bytes().to_vec())
}

const OLD_HASH: &str = "1111111111111111111111111111111111111111";
const NEW_HASH: &str = "2222222222222222222222222222222222222222";
const COMMIT: &str = "3333333333333333333333333333333333333333";

/// A lock-file update of the skill `name`, with `extra` more files added.
fn lock_plan(paths: &Paths, name: &str, extra: usize) -> Plan {
    let root = paths.shared_skills().join(name);
    let lock_before = json!({"version": 3, "skills": {name: {
        "source": "owner/SECRET-repo", "sourceType": "github",
        "sourceUrl": "https://user:SECRET@github.com/owner/repo.git",
        "skillPath": format!("skills/{name}/SKILL.md"), "skillFolderHash": OLD_HASH,
        "updatedAt": "2026-01-02T03:04:05.678Z", "commit": COMMIT,
    }, "other": {"skillFolderHash": OLD_HASH}}});
    let mut lock_after = lock_before.clone();
    lock_after["skills"][name]["skillFolderHash"] = json!(NEW_HASH);
    lock_after["skills"][name]["updatedAt"] = json!("2026-11-29T10:00:00.000Z");
    lock_after["skills"][name]
        .as_object_mut()
        .unwrap()
        .remove("commit");
    let mut changes = vec![
        file(
            root.join("scripts").join("run.sh"),
            Snap::Absent,
            bytes("echo"),
        ),
        file(root.join("SKILL.md"), bytes("old"), bytes("new")),
        file(root.join("Old.md"), bytes("gone"), Snap::Absent),
    ];
    for i in 0..extra {
        changes.push(file(
            root.join("more").join(format!("f{i}.md")),
            Snap::Absent,
            bytes("x"),
        ));
    }
    changes.push(Change {
        path: paths.skill_lock(),
        before: Snap::File(serde_json::to_vec_pretty(&lock_before).unwrap()),
        after: Snap::File(serde_json::to_vec_pretty(&lock_after).unwrap()),
        format: Format::Json,
        role: Role::Config,
        summary: None,
        warning: None,
    });
    let info = UpdatePlanInfo {
        method: UpdateMethod::SkillLock,
        asset_id: "0123456789abcdef".into(),
        asset_name: name.into(),
        from: OLD_HASH[..7].into(),
        to: NEW_HASH[..7].into(),
        origin: "owner/repo".into(),
        readers: vec![HarnessId::Claude, HarnessId::Codex],
        restart: false,
        undo: UndoScope::Full,
        folder: Some(FolderInfo {
            root: root.clone(),
            kept: (0..extra).map(|i| format!("mine/k{i}.md")).collect(),
            overwritten_local: vec!["SKILL.md".into()],
            executables: vec!["scripts/run.sh".into()],
        }),
        commits: None,
        network: vec![
            NetworkUse {
                host: "api.github.com".into(),
                what: file_list(),
                count: Some(1),
            },
            NetworkUse {
                host: "raw.githubusercontent.com".into(),
                what: changed_files(),
                count: Some(2),
            },
        ],
        cautions: vec![no_skills_cli(), overwrites_local()],
        affected_assets: Vec::new(),
        other_files: None,
        git: None,
        plugin: None,
    };
    Plan::new(
        PlanKind::Update,
        acm_core::text!("「{name}」を更新する", "Update “{name}”", name = name),
        Some("0123456789abcdef".into()),
        None,
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_dir_roots(vec![root])
    .with_update(info)
}

#[test]
fn an_update_plan_reads_as_its_folder_and_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    // A skill whose name would hide values by its name.
    let plan = lock_plan(&paths, "my-token", 0);
    let v = serde_json::to_value(display::view(&paths, &plan)).unwrap();
    assert_eq!(v["kind"], "update");
    assert_eq!(v["title"]["en"], "Update “my-token”");
    // `files` keeps the lock file only; the folder is counted apart.
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{files:#?}");
    assert_eq!(files[0]["path"], "~/.agents/.skill-lock.json");
    assert_eq!(files[0]["role"], "config");
    let lines = files[0]["lines"].as_array().unwrap();
    let line = |k: &str| {
        lines
            .iter()
            .find(|l| l["key"] == format!("skills.my-token.{k}"))
            .unwrap_or_else(|| panic!("{k}: {lines:#?}"))
            .clone()
    };
    assert_eq!(line("skillFolderHash")["before"], format!("\"{OLD_HASH}\""));
    assert_eq!(line("skillFolderHash")["after"], format!("\"{NEW_HASH}\""));
    assert_eq!(line("updatedAt")["after"], "\"2026-11-29T10:00:00.000Z\"");
    assert_eq!(line("commit")["before"], format!("\"{COMMIT}\""));
    assert!(line("commit").get("after").is_none());
    assert_eq!(lines.len(), 3, "only the three values change: {lines:#?}");
    assert!(!v.to_string().contains("SECRET"), "{v:#}");
    assert_eq!(v["masked"], false);
    let u = &v["update"];
    assert_eq!(
        u,
        &json!({
            "method": "skillLock",
            "from": "1111111",
            "to": "2222222",
            "origin": "owner/repo",
            "readers": ["claude", "codex"],
            "undo": "full",
            "folder": {
                "root": "~/.agents/skills/my-token",
                "added": 1, "modified": 1, "removed": 1,
                "paths": [
                    {"path": "scripts/run.sh", "action": "create"},
                    {"path": "SKILL.md", "action": "edit"},
                    {"path": "Old.md", "action": "delete"},
                ],
                "more": 0,
                "kept": [],
                "overwrittenLocal": ["SKILL.md"],
                "executables": ["scripts/run.sh"],
            },
            "network": [
                {"host": "api.github.com", "what": {"ja": "取得元のファイル一覧", "en": "The file list of the source"}, "count": 1},
                {"host": "raw.githubusercontent.com", "what": serde_json::to_value(changed_files()).unwrap(), "count": 2},
            ],
            "cautions": [
                serde_json::to_value(no_skills_cli()).unwrap(),
                serde_json::to_value(overwrites_local()).unwrap(),
            ],
        })
    );
}

#[test]
fn a_large_folder_is_counted_past_its_list() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let mut plan = lock_plan(&paths, "pdf", display::MAX_FOLDER_PATHS + 7);
    // The warnings are never cut.
    let many: Vec<String> = (0..display::MAX_FOLDER_PATHS + 5)
        .map(|i| format!("more/f{i}.md"))
        .collect();
    let folder = plan.update.as_mut().unwrap().folder.as_mut().unwrap();
    folder.overwritten_local = many.clone();
    folder.executables = many.clone();
    let v = serde_json::to_value(display::view(&paths, &plan)).unwrap();
    let f = &v["update"]["folder"];
    assert_eq!(f["overwrittenLocal"], json!(many));
    assert_eq!(f["executables"], json!(many));
    assert_eq!(f["added"], (display::MAX_FOLDER_PATHS + 8) as u64);
    assert_eq!(
        f["paths"].as_array().unwrap().len(),
        display::MAX_FOLDER_PATHS
    );
    // 3 files and the extra ones change; the list shows the first of them.
    assert_eq!(f["more"], 3 + 7);
    assert_eq!(
        f["kept"].as_array().unwrap().len(),
        display::MAX_FOLDER_PATHS
    );
    assert_eq!(f["keptMore"], 7);
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
}

#[test]
fn other_plans_have_no_update_part() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let mut plan = lock_plan(&paths, "pdf", 0);
    plan.update = None;
    plan.kind = PlanKind::Restore;
    let v = serde_json::to_value(display::view(&paths, &plan)).unwrap();
    assert!(v.get("update").is_none());
    // Without the update's folder, every file is listed; the lock file still
    // shows its three values (a restore of an update puts them back).
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 4, "{files:#?}");
    let lock = files.iter().find(|f| f["role"] == "config").unwrap();
    assert!(lock.to_string().contains(NEW_HASH), "{lock:#}");
}

/// The keys of `interface UpdatePlanView` in `ui/src/lib/types.ts` (the
/// nested ones too).
fn ts_keys() -> BTreeSet<String> {
    let ts = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/types.ts"),
    )
    .unwrap();
    let start = ts
        .find("export interface UpdatePlanView {")
        .expect("UpdatePlanView in types.ts");
    let block = &ts[start..];
    let end = block.find("\n}").unwrap();
    let block = &block[..end];
    let mut keys = BTreeSet::new();
    let b = block.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let s = i;
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let mut j = i;
            if j < b.len() && b[j] == b'?' {
                j += 1;
            }
            if j < b.len() && b[j] == b':' {
                keys.insert(block[s..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    keys
}

/// Every key of a view object, nested ones too.
fn json_keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.insert(k.clone());
                // Server sentences (`Text`), not keys of the view.
                if !matches!(k.as_str(), "what" | "cautions" | "predicted") {
                    json_keys(x, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| json_keys(x, out)),
        _ => {}
    }
}

/// The view as Rust writes it has the keys the screen reads (`types.ts`),
/// and the other way round.
#[test]
fn the_view_has_the_shape_of_types_ts() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path());
    let mut plan = lock_plan(&paths, "pdf", display::MAX_FOLDER_PATHS + 1);
    // Every optional part set.
    let u = plan.update.as_mut().unwrap();
    u.git = Some(GitPlanInfo {
        toplevel: paths.home().join("src/tools"),
        branch: "main".into(),
        remote: "origin".into(),
        host: Some("github.com".into()),
        added: 1,
        modified: 0,
        removed: 0,
        files: vec![("skills/a/new.md".into(), "create")],
        executables: Vec::new(),
        config: vec![ConfigName {
            scope: "global".into(),
            name: "credential.helper".into(),
        }],
        hooks: vec!["post-merge".into()],
    });
    u.restart = true;
    u.commits = Some(Commits {
        count: 1,
        list: vec![CommitInfo {
            sha: "abc1234".into(),
            subject: "Fix the parser".into(),
        }],
    });
    u.affected_assets = vec!["fedcba9876543210".into()];
    u.other_files = Some(4);
    // A CLI update's part (P5d), every optional key set: names it could
    // not read, and more copies than the list holds.
    u.plugin = Some(PluginPlanInfo {
        harness: HarnessId::Copilot,
        key: "demo@market".into(),
        predicted: vec![acm_core::text!("予想", "Predicted")],
        brings: PluginBrings {
            known: true,
            hooks: true,
            mcp_servers: Vec::new(),
            mcp_unnamed: true,
            lsp_servers: Vec::new(),
            lsp_unnamed: true,
            dependencies: vec!["left-pad".into()],
            bin: true,
        },
        copy_same: true,
        settings: "~/.copilot/settings.json".into(),
        cleanup_markets: vec!["dirmkt".into()],
        cleanup: (0..display::MAX_FOLDER_PATHS + 2)
            .map(|i| format!("~/.copilot/installed-plugins/dirmkt/p{i}"))
            .collect(),
        cleanup_entries: (0..display::MAX_FOLDER_PATHS + 3)
            .map(|i| format!("p{i}@dirmkt"))
            .collect(),
    });
    let v = serde_json::to_value(display::view(&paths, &plan)).unwrap();
    assert_eq!(v["update"]["plugin"]["cleanupMore"], 2, "{v:#}");
    assert_eq!(v["update"]["plugin"]["cleanupEntriesMore"], 3, "{v:#}");
    let mut rust = BTreeSet::new();
    json_keys(&v["update"], &mut rust);
    let ts = ts_keys();
    let missing: Vec<&String> = rust.iter().filter(|k| !ts.contains(*k)).collect();
    assert!(
        missing.is_empty(),
        "not in types.ts: {missing:?} (types.ts has {ts:?})"
    );
    // And every key of types.ts is written by Rust.
    let unwritten: Vec<&String> = ts
        .iter()
        .filter(|k| !rust.contains(*k) && !matches!(k.as_str(), "full" | "git" | "none"))
        .collect();
    assert!(unwritten.is_empty(), "not written by Rust: {unwritten:?}");
}
