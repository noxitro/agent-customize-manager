//! Restoring updates (P5, `update::restore`), in a fake home.
//!
//! A lock-file skill: the files of its folder go back to the byte, the lock
//! file gets back the three values of the skill only (a `commit` the update
//! removed back in its place), the folder is declared again so a folder
//! that is gone can be made again, and folders are never removed. A restore
//! of the restore puts the update back, with a counted title.
//!
//! A git working tree (with the real git; skipped when git is not on
//! `PATH`): the undo is `git reset --keep` back to the commit before the
//! update, planned only while `HEAD` is the update's commit on its branch,
//! refused with the reason otherwise (local changes in the files it
//! changes named); the restore of the undo is the fast-forward again; older
//! versions of acm find nothing to restore in either backup.
//!
//! Nothing here touches the real profile or the network: the repositories
//! are in a fake home under cargo's folder for test files, git runs with an
//! emptied environment (a temporary `HOME`, no system settings, a temporary
//! global settings file, a ceiling above which it looks for no repository),
//! and the remote is a bare repository in the fake home.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use acm_core::cli::{self, KEPT_VARS};
use acm_core::model::{Kind, UpdateCode, UpdateMethod};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::Describe;
use acm_core::update::{CheckCtx, GithubBase, OutcomeKind, git, restore};
use acm_core::write::display;
use acm_core::write::engine::{
    self, Applied, Change, Expect, Format, Hooks, Plan, PlanKind, Role, Snap, WriteError,
};
use acm_core::write::jsonc_edit::Seg;
use acm_core::write::subject::{GitUndo, LockUndo, Subject, UpdateSubject};
use acm_core::write::value_ops::{JsonWork, ordered_eq};
use serde::Deserialize;
use serde_json::{Value, json};

const OLD_HASH: &str = "1111111111111111111111111111111111111111";
const NEW_HASH: &str = "2222222222222222222222222222222222222222";
const OLD_COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";
const OLD_TIME: &str = "2026-01-02T00:00:00.000Z";
const NEW_TIME: &str = "2026-11-29T01:02:03.004Z";

/// The lock file as the skills tool writes it: two spaces, no newline at
/// the end, keys acm does not know, `commit` between two other keys.
fn lock_text() -> String {
    let v = json!({
        "version": 3,
        "skills": {
            "pdf": {
                "source": "owner/repo",
                "sourceType": "github",
                "sourceUrl": "https://github.com/owner/repo.git",
                "skillPath": "skills/pdf/SKILL.md",
                "skillFolderHash": OLD_HASH,
                "commit": OLD_COMMIT,
                "installedAt": "2026-01-01T00:00:00.000Z",
                "updatedAt": OLD_TIME,
                "futureKey": {"a": [1, 2]}
            },
            "other": {
                "source": "owner/other",
                "sourceType": "github",
                "skillPath": "skills/other/SKILL.md",
                "skillFolderHash": "3".repeat(40),
                "updatedAt": OLD_TIME
            }
        },
        "dismissed": {"findSkillsPrompt": true},
        "lastSelectedAgents": ["claude-code"]
    });
    serde_json::to_string_pretty(&v).unwrap()
}

struct Home {
    _tmp: tempfile::TempDir,
    paths: Paths,
}

impl Home {
    fn new() -> Home {
        let tmp = tempfile::tempdir().unwrap();
        let h = Home {
            paths: Paths::from_home(tmp.path()),
            _tmp: tmp,
        };
        h.put("SKILL.md", b"---\nname: pdf\ndescription: v1\n---\nv1\n");
        h.put("a.md", b"a1\n");
        h.put("sub/old.md", b"old\n");
        h.put("mine.md", b"the person's own file\n");
        fs::write(h.lock(), lock_text()).unwrap();
        h
    }

    fn skill(&self) -> PathBuf {
        self.paths.shared_skills().join("pdf")
    }

    fn lock(&self) -> PathBuf {
        self.paths.home().join(".agents").join(".skill-lock.json")
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let p = self.skill().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn lock_value(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.lock()).unwrap()).unwrap()
    }

    /// Every file of the skill folder (relative, `/`) with its bytes.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(root, &p, out);
                } else {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((rel, fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.skill(), &self.skill(), &mut out);
        out.sort();
        out
    }
}

fn change(path: PathBuf, before: Snap, after: Snap, role: Role, format: Format) -> Change {
    Change {
        path,
        before,
        after,
        format,
        role,
        summary: None,
        warning: None,
    }
}

fn file(path: PathBuf, before: Snap, after: Snap) -> Change {
    change(path, before, after, Role::File, Format::Raw)
}

fn bytes(b: &[u8]) -> Snap {
    Snap::File(b.to_vec())
}

/// The lock file as an update writes it: the three values of `pdf` edited
/// in place (`commit` removed), and the key before `commit`.
fn updated_lock(text: &str) -> (String, Option<String>) {
    let at = [Seg::key("skills"), Seg::key("pdf")];
    let mut w = JsonWork::parse(text).unwrap();
    w.set(&at, "skillFolderHash", json!(NEW_HASH)).unwrap();
    w.set(&at, "updatedAt", json!(NEW_TIME)).unwrap();
    let removed = w.remove(&at, "commit").unwrap().unwrap();
    w.check(true).unwrap();
    (w.text().to_string(), removed.prev_key)
}

/// The update of `pdf` as the lock-file skills plan it: `SKILL.md` and
/// `sub/old.md` changed, `a.md` removed, `new/deep/n.md` added (in two
/// new folders), and the lock file last.
fn update_plan(h: &Home) -> Plan {
    let root = h.skill();
    let text = fs::read_to_string(h.lock()).unwrap();
    let (after, commit_after) = updated_lock(&text);
    let entry =
        serde_json::to_string(&serde_json::from_str::<Value>(&text).unwrap()["skills"]["pdf"])
            .unwrap();
    let changes = vec![
        file(
            root.join("SKILL.md"),
            bytes(&fs::read(root.join("SKILL.md")).unwrap()),
            bytes(b"---\nname: pdf\ndescription: v2\n---\nv2\n"),
        ),
        file(root.join("sub/old.md"), bytes(b"old\n"), bytes(b"new\n")),
        file(root.join("new/deep/n.md"), Snap::Absent, bytes(b"n\n")),
        file(root.join("a.md"), bytes(b"a1\n"), Snap::Absent),
        change(
            h.lock(),
            bytes(text.as_bytes()),
            bytes(after.as_bytes()),
            Role::Config,
            Format::Json,
        ),
    ];
    let subject = UpdateSubject {
        asset_name: "pdf".into(),
        method: UpdateMethod::SkillLock,
        from: OLD_HASH[..7].into(),
        to: NEW_HASH[..7].into(),
        origin: "owner/repo".into(),
        lock: Some(LockUndo {
            file: h.lock(),
            key: "pdf".into(),
            skill_folder_hash: OLD_HASH.into(),
            updated_at: Some(OLD_TIME.into()),
            commit: Some(OLD_COMMIT.into()),
            commit_after,
            entry: Some(entry),
        }),
        git: None,
        created_dirs: vec![root.join("new"), root.join("new/deep")],
        dir_roots: vec![root.clone()],
        assets: vec!["0123456789abcdef".into()],
    };
    Plan::new(
        PlanKind::Update,
        subject.title(),
        Some("0123456789abcdef".into()),
        None,
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject))
    .with_dir_roots(vec![root])
}

/// The update applied: its backup id.
fn updated(h: &Home) -> String {
    engine::apply(&h.paths, &update_plan(h), &Hooks::default())
        .unwrap()
        .backup_id
}

/// The lock file without the three values of `pdf`.
fn without_three(v: &Value) -> Value {
    let mut v = v.clone();
    let e = v["skills"]["pdf"].as_object_mut().unwrap();
    for k in restore::LOCK_VALUES {
        e.shift_remove(k);
    }
    v
}

fn lock_change(p: &Plan, h: &Home) -> Option<Change> {
    p.changes.iter().find(|c| c.path == h.lock()).cloned()
}

#[test]
fn a_restore_puts_the_folder_and_the_lock_back_to_the_byte() {
    let h = Home::new();
    let files = h.files();
    let lock = fs::read(h.lock()).unwrap();
    let id = updated(&h);
    assert_ne!(h.files(), files);
    assert!(h.skill().join("new/deep/n.md").is_file());

    let r = engine::plan_restore(&h.paths, &id).unwrap();
    assert_eq!(r.kind, PlanKind::Restore);
    assert_eq!(r.title.ja(), "バックアップから戻す: 「pdf」を更新する");
    assert_eq!(r.title.en(), "Restore from backup: Update “pdf”");
    // The folder is declared again; the lock file comes last.
    assert_eq!(r.dir_roots, vec![h.skill()]);
    assert_eq!(r.changes.last().unwrap().path, h.lock());
    assert_eq!(r.changes.last().unwrap().role, Role::Config);
    assert!(
        r.changes.iter().all(|c| c.warning.is_none()),
        "nothing changed since"
    );
    let notes: Vec<&str> = r.notes.iter().map(|n| n.en()).collect();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("only this skill’s three values")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("folders the update added stay")),
        "{notes:?}"
    );

    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    assert_eq!(h.files(), files);
    // `commit` is back in its place: the lock file is as it was, byte for
    // byte (two spaces, no newline at the end, the keys in their order).
    assert_eq!(fs::read(h.lock()).unwrap(), lock);
    // Folders are never removed: the two the update made stay, empty.
    assert!(h.skill().join("new/deep").is_dir());
    assert_eq!(fs::read_dir(h.skill().join("new/deep")).unwrap().count(), 0);
}

#[test]
fn the_other_skills_records_stay_as_they_are_now() {
    let h = Home::new();
    let id = updated(&h);
    // The skills tool updates another skill afterwards (and writes the
    // file again its own way).
    let mut v = h.lock_value();
    v["skills"]["other"]["skillFolderHash"] = json!("4".repeat(40));
    v["skills"]["other"]["updatedAt"] = json!(NEW_TIME);
    fs::write(h.lock(), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let before = h.lock_value();

    let r = engine::plan_restore(&h.paths, &id).unwrap();
    let c = lock_change(&r, &h).unwrap();
    assert!(
        c.warning
            .as_ref()
            .unwrap()
            .en()
            .contains("only this skill’s three values"),
        "{:?}",
        c.warning
    );
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    let back = h.lock_value();
    let pdf = &back["skills"]["pdf"];
    assert_eq!(pdf["skillFolderHash"], OLD_HASH);
    assert_eq!(pdf["updatedAt"], OLD_TIME);
    assert_eq!(pdf["commit"], OLD_COMMIT);
    // The other skill keeps its later update; everything else is as now.
    assert_eq!(back["skills"]["other"]["skillFolderHash"], "4".repeat(40));
    assert!(ordered_eq(&without_three(&before), &without_three(&back)));
    // `commit` is still where it was (after `skillFolderHash`).
    let keys: Vec<&String> = pdf.as_object().unwrap().keys().collect();
    let at = keys.iter().position(|k| *k == "commit").unwrap();
    assert_eq!(keys[at - 1], "skillFolderHash");
}

#[test]
fn commit_goes_to_the_end_when_its_neighbours_are_gone() {
    let h = Home::new();
    let id = updated(&h);
    // The key before `commit` is gone, and the text around it changed.
    let mut v = h.lock_value();
    v["skills"]["pdf"]
        .as_object_mut()
        .unwrap()
        .shift_remove("skillFolderHash");
    fs::write(h.lock(), serde_json::to_string(&v).unwrap()).unwrap();
    let before = h.lock_value();
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    let back = h.lock_value();
    let pdf = back["skills"]["pdf"].as_object().unwrap();
    for (k, want) in [
        ("skillFolderHash", OLD_HASH),
        ("updatedAt", OLD_TIME),
        ("commit", OLD_COMMIT),
    ] {
        assert_eq!(pdf[k], want, "{k}");
    }
    assert!(ordered_eq(&without_three(&before), &without_three(&back)));
    // Still strict JSON.
    serde_json::from_slice::<Value>(&fs::read(h.lock()).unwrap()).unwrap();
}

#[test]
fn a_folder_gone_since_is_made_again() {
    let h = Home::new();
    let id = updated(&h);
    // The update left `sub/` with its new file; the person removes it.
    fs::remove_dir_all(h.skill().join("sub")).unwrap();
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    assert!(
        r.changes
            .iter()
            .any(|c| c.path == h.skill().join("sub/old.md") && c.warning.is_some()),
        "changed since acm wrote it"
    );
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    assert_eq!(fs::read(h.skill().join("sub/old.md")).unwrap(), b"old\n");
}

#[test]
fn restores_of_restores_count_and_put_the_update_back() {
    let h = Home::new();
    let id = updated(&h);
    let updated_files = h.files();
    let updated_lock = fs::read(h.lock()).unwrap();
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    let done = engine::apply(&h.paths, &r, &Hooks::default()).unwrap();

    // The restore of the restore is the update again.
    let rr = engine::plan_restore(&h.paths, &done.backup_id).unwrap();
    assert_eq!(rr.title.ja(), "バックアップから戻す(×2): 「pdf」を更新する");
    assert_eq!(rr.title.en(), "Restore from backup (×2): Update “pdf”");
    assert_eq!(rr.dir_roots, vec![h.skill()]);
    let Some(Subject::Restore {
        depth, update_base, ..
    }) = &rr.subject
    else {
        panic!("{:?}", rr.subject);
    };
    assert_eq!(*depth, 2);
    assert_eq!(
        update_base.as_ref().map(|u| u.method),
        Some(UpdateMethod::SkillLock)
    );
    let done2 = engine::apply(&h.paths, &rr, &Hooks::default()).unwrap();
    assert_eq!(h.lock_value()["skills"]["pdf"]["skillFolderHash"], NEW_HASH);
    assert!(h.lock_value()["skills"]["pdf"].get("commit").is_none());
    assert_eq!(fs::read(h.lock()).unwrap(), updated_lock);
    // The folders the update made are still there: the files are as the
    // update left them.
    assert_eq!(h.files(), updated_files);

    let rrr = engine::plan_restore(&h.paths, &done2.backup_id).unwrap();
    assert_eq!(rrr.title.en(), "Restore from backup (×3): Update “pdf”");
}

#[test]
fn a_restore_made_before_another_change_is_stale() {
    let h = Home::new();
    let id = updated(&h);
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    let mut v = h.lock_value();
    v["skills"]["other"]["updatedAt"] = json!(NEW_TIME);
    fs::write(h.lock(), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let err = engine::apply(&h.paths, &r, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "stale", "{err:?}");
    // Nothing was written.
    assert!(h.skill().join("new/deep/n.md").is_file());
}

#[test]
fn a_failed_restore_puts_everything_back() {
    let h = Home::new();
    let id = updated(&h);
    let files = h.files();
    let lock = fs::read(h.lock()).unwrap();
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    let target = h.lock();
    let hooks = Hooks {
        fail_put: Some(Box::new(move |p: &Path| p == target)),
        ..Hooks::default()
    };
    engine::apply(&h.paths, &r, &hooks).unwrap_err();
    assert_eq!(h.files(), files);
    assert_eq!(fs::read(h.lock()).unwrap(), lock);
}

/// What acm refuses to restore, with the reason.
#[test]
fn what_acm_does_not_restore() {
    // The skill's record is gone from the lock file (the skill was removed).
    let h = Home::new();
    let id = updated(&h);
    let mut v = h.lock_value();
    v["skills"].as_object_mut().unwrap().shift_remove("pdf");
    fs::write(h.lock(), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert!(err.to_string().contains("「pdf」の記録が無い"), "{err}");

    // The lock file is not strict JSON any more.
    let h = Home::new();
    let id = updated(&h);
    let text = fs::read_to_string(h.lock()).unwrap();
    fs::write(h.lock(), format!("// note\n{text}")).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert_eq!(err.code(), "parse", "{err:?}");

    // Two records of the skill that differ only in case.
    let h = Home::new();
    let id = updated(&h);
    let mut v = h.lock_value();
    let e = v["skills"]["pdf"].clone();
    v["skills"]["PDF"] = e;
    fs::write(h.lock(), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert!(err.to_string().contains("大文字と小文字だけ"), "{err}");

    // The skill folder is gone.
    let h = Home::new();
    let id = updated(&h);
    fs::remove_dir_all(h.skill()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert!(err.to_string().contains("取り除かれた"), "{err}");

    // A record whose folder is not a skill folder of the shared folder
    // (acm never writes one): not restored.
    let h = Home::new();
    let id = updated(&h);
    let manifest = h.paths.backups_dir().join(&id).join("manifest.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["subject"]["dirRoots"] = json!([h.paths.home().join(".agents")]);
    fs::write(&manifest, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert_eq!(err.code(), "backup_failed", "{err:?}");
    // ... nor one with a file outside the folder.
    let h = Home::new();
    let id = updated(&h);
    let manifest = h.paths.backups_dir().join(&id).join("manifest.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["entries"][0]["path"] = json!(h.paths.home().join(".agents").join("x.md"));
    fs::write(&manifest, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert_eq!(err.code(), "backup_failed", "{err:?}");

    // Nothing to put back: everything is as at the backup.
    let h = Home::new();
    let id = updated(&h);
    let r = engine::plan_restore(&h.paths, &id).unwrap();
    engine::apply(&h.paths, &r, &Hooks::default()).unwrap();
    let err = engine::plan_restore(&h.paths, &id).unwrap_err();
    assert_eq!(err.code(), "unsupported", "{err:?}");
}

/// Updates by an official CLI are not restored by acm, nor a git update
/// whose record does not say where it was (read from the record, before
/// anything is started).
#[test]
fn other_methods() {
    let h = Home::new();
    let mut m = engine::read_backup(&h.paths, &updated(&h)).unwrap();
    let Some(Subject::Update(u)) = &mut m.subject else {
        panic!()
    };
    u.method = UpdateMethod::ClaudePlugin;
    assert!(restore::restorable(&m).is_err());
    let err = restore::plan(&h.paths, &m.id, &m).unwrap_err();
    assert_eq!(err.code(), UpdateCode::NotRestorable.as_str());
    let Some(Subject::Update(u)) = &mut m.subject else {
        panic!()
    };
    u.method = UpdateMethod::Git;
    let why = restore::restorable(&m).unwrap_err();
    assert!(
        why.en().contains("does not say where the git update was"),
        "{}",
        why.en()
    );
    let err = restore::plan(&h.paths, &m.id, &m).unwrap_err();
    assert_eq!(err.code(), UpdateCode::NotRestorable.as_str());
    assert!(matches!(err, WriteError::Refused { .. }), "{err:?}");
    // A record in the shape acm writes can be restored (as far as the
    // record says; the working tree is the plan's to read).
    let Some(Subject::Update(u)) = &mut m.subject else {
        panic!()
    };
    let top = h.paths.home().join("src").join("tools");
    let undo = GitUndo {
        git_dir: top.join(".git"),
        toplevel: top,
        branch: "main".into(),
        remote: "origin".into(),
        host: String::new(),
        from: OLD_HASH.into(),
        to: NEW_HASH.into(),
    };
    u.git = Some(undo.clone());
    assert!(restore::restorable(&m).is_ok());
    // ... and not one whose `.git` is elsewhere, or with one commit.
    for broken in [
        GitUndo {
            git_dir: h.paths.home().join(".git"),
            ..undo.clone()
        },
        GitUndo {
            to: OLD_HASH.into(),
            ..undo.clone()
        },
        GitUndo {
            branch: "-x".into(),
            ..undo.clone()
        },
    ] {
        let Some(Subject::Update(u)) = &mut m.subject else {
            panic!()
        };
        u.git = Some(broken);
        assert!(restore::restorable(&m).is_err());
    }
}

/// Older versions of acm read the backup as a switch's and put every file
/// back whole, the lock file included (what `engine::restore_entries`
/// does).
#[test]
fn older_versions_put_the_whole_lock_file_back() {
    let h = Home::new();
    let lock = fs::read(h.lock()).unwrap();
    let id = updated(&h);
    let m = engine::read_backup(&h.paths, &id).unwrap();
    let raw: Value = serde_json::from_slice(
        &fs::read(h.paths.backups_dir().join(&id).join("manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["kind"], "toggle");
    let mut v = h.lock_value();
    v["skills"]["other"]["updatedAt"] = json!(NEW_TIME);
    fs::write(h.lock(), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    let r = engine::restore_entries(&h.paths, &id, &m).unwrap();
    let c = lock_change(&r, &h).unwrap();
    assert_eq!(c.after, Snap::File(lock));
}

// ---- git working trees (P5c) -------------------------------------------------------------

/// A fake home under cargo's folder for test files, and git.
struct GitHome {
    _tmp: tempfile::TempDir,
    /// The test's folder (the fake home is `root/home`).
    root: PathBuf,
    home: PathBuf,
    paths: Paths,
    git: PathBuf,
}

/// The remote (bare), the working tree with the skills `a` and `b`, and
/// another clone of the remote to push from.
struct Repos {
    up: PathBuf,
    work: PathBuf,
    other: PathBuf,
}

/// An applied git update of `a`: its backup, the commits before and after.
struct Updated {
    backup: String,
    from: String,
    to: String,
}

/// `None` (the test is skipped) when git is not on `PATH`.
fn git_home() -> Option<GitHome> {
    let Ok(spec) = cli::resolve_in("git", &cli::SearchEnv::from_process()) else {
        eprintln!("git が見つからないため飛ばします");
        return None;
    };
    let tmp = tempfile::Builder::new()
        .prefix("update_restore-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let root = tmp.path().to_path_buf();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = acm test\n\temail = acm-test\n\
         [init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n",
    )
    .unwrap();
    let paths = Paths::from_home(&home);
    Some(GitHome {
        _tmp: tmp,
        root,
        home,
        paths,
        git: spec.program,
    })
}

fn skill_md(name: &str) -> String {
    format!("---\nname: {name}\ndescription: Skill {name}\n---\n\nBody of {name}.\n")
}

impl GitHome {
    /// git in `dir` with an emptied environment (see the module docs).
    fn raw(&self, dir: &Path, args: &[&str]) -> Output {
        let mut c = Command::new(&self.git);
        c.arg("-C").arg(dir).args(args).env_clear();
        for k in KEPT_VARS {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        c.env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_CEILING_DIRECTORIES", &self.root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        c.output().unwrap()
    }

    /// [`GitHome::raw`] that must succeed; its output.
    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.raw(dir, args);
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn head(&self, dir: &Path) -> String {
        self.git(dir, &["rev-parse", "HEAD"])
    }

    fn branch(&self, dir: &Path) -> String {
        self.git(dir, &["branch", "--show-current"])
    }

    /// A commit of `file` with `text` in `dir`.
    fn commit(&self, dir: &Path, file: &str, text: &str) {
        let p = dir.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", file]);
    }

    /// The remote, the working tree (skills `a`, with `old.md`, and `b`)
    /// pushed and tracking `origin/main`, and `other`, read by acm through
    /// junctions `~/.claude/skills/{a,b}`.
    fn repos(&self) -> Repos {
        let up = self.home.join("remotes").join("up.git");
        let src = self.home.join("src");
        fs::create_dir_all(&up).unwrap();
        self.git(&up, &["init", "-q", "--bare", "-b", "main"]);
        let work = src.join("work");
        fs::create_dir_all(&work).unwrap();
        self.git(&work, &["init", "-q", "-b", "main"]);
        self.commit(&work, "skills/a/SKILL.md", &skill_md("a"));
        self.commit(&work, "skills/a/old.md", "old\n");
        self.commit(&work, "skills/b/SKILL.md", &skill_md("b"));
        self.git(&work, &["remote", "add", "origin", up.to_str().unwrap()]);
        self.git(&work, &["push", "-q", "-u", "origin", "main"]);
        self.git(&src, &["clone", "-q", up.to_str().unwrap(), "other"]);
        for name in ["a", "b"] {
            let link = self.home.join(".claude").join("skills").join(name);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            junction::create(work.join("skills").join(name), &link).unwrap();
        }
        Repos {
            up,
            work,
            other: src.join("other"),
        }
    }

    /// The update of `a` as acm plans it, from a fresh scan.
    fn plan_update(&self) -> Plan {
        let resp = scan::scan(&self.paths);
        let a = resp
            .assets
            .iter()
            .find(|a| a.kind == Kind::Skill && a.name == "a")
            .expect("skill a");
        let cancel = AtomicBool::new(false);
        let github = GithubBase::production();
        let ctx = CheckCtx {
            paths: &self.paths,
            github: &github,
            now: SystemTime::now(),
            cancel: &cancel,
        };
        git::plan(&ctx, &resp, a).unwrap()
    }

    /// The remote gets a commit that changes `a/SKILL.md`, adds `a/new.md`
    /// and removes `a/old.md`; acm fast-forwards to it.
    fn updated(&self, r: &Repos) -> Updated {
        let from = self.head(&r.work);
        let other = &r.other;
        fs::write(
            other.join("skills/a/SKILL.md"),
            format!("{}New.\n", skill_md("a")),
        )
        .unwrap();
        fs::write(other.join("skills/a/new.md"), "new\n").unwrap();
        fs::remove_file(other.join("skills/a/old.md")).unwrap();
        self.git(other, &["add", "-A"]);
        self.git(other, &["commit", "-q", "-m", "update a"]);
        self.git(other, &["push", "-q"]);
        let to = self.head(other);
        let applied = self.apply(&self.plan_update()).unwrap();
        assert_eq!(self.head(&r.work), to);
        Updated {
            backup: applied.backup_id,
            from,
            to,
        }
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, WriteError> {
        engine::apply(&self.paths, plan, &Hooks::default())
    }

    fn restore(&self, backup: &str) -> Result<Plan, WriteError> {
        engine::plan_restore(&self.paths, backup)
    }

    /// The manifest of the backup `id`, as it is on disk.
    fn manifest(&self, id: &str) -> Value {
        let p = self.paths.backups_dir().join(id).join("manifest.json");
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    }

    fn backups(&self) -> usize {
        fs::read_dir(self.paths.backups_dir()).map_or(0, |d| d.count())
    }
}

/// The code and the English message of a refused plan.
fn refusal(r: Result<Plan, WriteError>) -> (String, String) {
    match r {
        Err(e) => (e.code().to_string(), e.problem().message().en().to_string()),
        Ok(p) => panic!("a plan was made: {}", p.title.en()),
    }
}

/// The code, the English lines and the files named (in a list of their
/// own, not in the lines) of a refused plan.
fn refused_files(r: Result<Plan, WriteError>) -> (String, String, Vec<String>) {
    match r {
        Err(e) => {
            let p = e.problem();
            let lines: Vec<String> = p.lines.iter().map(|l| l.en().to_string()).collect();
            (e.code().to_string(), lines.join(" "), p.paths)
        }
        Ok(p) => panic!("a plan was made: {}", p.title.en()),
    }
}

/// Writes `text` with a time a minute back: git compares times in whole
/// seconds, so a file written again within the same second looks untouched.
fn write_at_another_time(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - std::time::Duration::from_secs(60))
        .unwrap();
}

fn notes_en(p: &Plan) -> String {
    p.notes
        .iter()
        .map(|n| n.en().to_string())
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The last arguments of the plan's one command.
fn tail(p: &Plan, n: usize) -> Vec<String> {
    let [c] = p.commands.as_slice() else {
        panic!("{:?}", p.commands)
    };
    c.args[c.args.len() - n..].to_vec()
}

/// A program that writes `marker` when git starts it (through its shell).
fn marker_hook(dir: &Path, name: &str, marker: &Path) {
    let m = marker.to_str().unwrap().replace('\\', "/");
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join(name),
        format!("#!/bin/sh\necho ran > '{m}'\nexit 0\n"),
    )
    .unwrap();
}

/// The undo: `reset --keep` back to the commit before the update, in the
/// toplevel, with no hook and no fsmonitor program; no file is copied; the
/// screen gets the folder in the `~` form and what changes.
#[test]
fn a_git_update_is_undone_with_reset_keep() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    let ran = e.root.join("hook-ran");
    let hooks = r.work.join(".git/hooks");
    for h in ["post-checkout", "post-merge", "reference-transaction"] {
        marker_hook(&hooks, h, &ran);
    }
    let fsmon = e.root.join("fsmonitor-ran");
    marker_hook(&e.root, "fsmon.sh", &fsmon);
    let script = e.root.join("fsmon.sh").to_str().unwrap().replace('\\', "/");
    e.git(&r.work, &["config", "core.fsmonitor", &script]);
    let u = e.updated(&r);
    assert!(!ran.exists() && !fsmon.exists());

    let plan = e.restore(&u.backup).unwrap();
    assert_eq!(plan.kind, PlanKind::Restore);
    assert_eq!(plan.title.ja(), "「a」の git の更新を取り消す");
    assert_eq!(plan.title.en(), "Undo the git update of “a”");
    assert!(plan.changes.is_empty() && plan.kept.is_empty() && plan.dir_roots.is_empty());
    assert_eq!(plan.held_bytes(), 0);
    let c = &plan.commands[0];
    assert_eq!((c.program.as_str(), c.harness), ("git", None));
    assert_eq!(tail(&plan, 3), ["reset", "--keep", u.from.as_str()]);
    assert!(
        !c.args
            .iter()
            .any(|a| a == "--hard" || a.contains("ORIG_HEAD") || a == "-C"),
        "{:?}",
        c.args
    );
    let hooks_off = format!("core.hooksPath={}", e.paths.git_no_hooks_dir().display());
    for pair in [["-c", hooks_off.as_str()], ["-c", "core.fsmonitor=false"]] {
        assert!(c.args.windows(2).any(|w| w == pair), "{pair:?}");
    }
    assert_eq!(c.cwd_shown.as_deref(), Some("~/src/work"));
    let top = fs::canonicalize(&r.work).unwrap();
    assert_eq!(
        c.expect,
        Expect::GitResetKeep {
            toplevel: top,
            branch: "main".into(),
            from: u.to.clone(),
            to: u.from.clone(),
        }
    );
    let Some(Subject::Restore {
        of_id,
        depth,
        update_base,
        legacy_title,
        ..
    }) = &plan.subject
    else {
        panic!("{:?}", plan.subject)
    };
    assert_eq!((of_id.as_deref(), *depth), (Some(u.backup.as_str()), 1));
    assert_eq!(
        update_base.as_ref().map(|b| b.method),
        Some(UpdateMethod::Git)
    );
    assert_eq!(
        legacy_title.as_deref(),
        Some("「a」のリポジトリを git で更新する")
    );
    let notes = notes_en(&plan);
    let (from7, to7) = (git::short(&u.from), git::short(&u.to));
    for want in [
        "git rewrites the working tree that the links point into (~/src/work)".to_string(),
        format!("git reset --keep moves HEAD of the branch “main” back from {to7} to {from7}"),
        "Files that change: skills/a/SKILL.md, skills/a/new.md, skills/a/old.md".to_string(),
    ] {
        assert!(notes.contains(&want), "{want}: {notes}");
    }
    assert!(!notes.contains("stay in the working tree"), "{notes}");
    // On the screen: a restore, the command in the toplevel, no full path.
    let v = serde_json::to_value(display::view(&e.paths, &plan)).unwrap();
    assert_eq!(v["kind"], "restore");
    assert_eq!(v["commands"][0]["cwd"], "~/src/work");
    assert!(v["files"].as_array().unwrap().is_empty());
    assert!(v.get("update").is_none(), "{v}");
    let json = v.to_string();
    assert!(!json.contains("update_restore-"), "a full path: {json}");

    let undone = e.apply(&plan).unwrap();
    assert_eq!(e.head(&r.work), u.from);
    assert_eq!(e.branch(&r.work), "main");
    // Where `HEAD` went (the result's "what changed").
    let o = undone.outcome.clone().unwrap();
    assert_eq!(
        (o.from.as_deref(), o.to.as_deref()),
        (Some(to7.as_str()), Some(from7.as_str())),
        "{undone:?}"
    );
    assert!(undone.notes.is_empty(), "{undone:?}");
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/SKILL.md")).unwrap(),
        skill_md("a")
    );
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/old.md")).unwrap(),
        "old\n"
    );
    assert!(!r.work.join("skills/a/new.md").exists());
    assert!(!ran.exists(), "a hook ran");
    assert!(!fsmon.exists(), "the fsmonitor program ran");
    // The undo's backup: no file copied, a restore of the git update.
    let names: Vec<String> = fs::read_dir(&undone.backup_dir)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["manifest.json"]);
    let m = e.manifest(&undone.backup_id);
    assert_eq!(
        (m["kind"].as_str(), m["status"].as_str()),
        (Some("restore"), Some("applied"))
    );
    assert_eq!(m["entries"], json!([]));
    assert_eq!(m["commands"], json!(["git"]));
    assert_eq!(m["subject"]["type"], "restore");
    assert_eq!(m["subject"]["updateBase"]["method"], "git");
    assert_eq!(m["subject"]["updateBase"]["git"]["from"], u.from.as_str());
    // Both backups can be restored, as far as their records say.
    let list = engine::list_backups(&e.paths);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|m| restore::restorable(m).is_ok()));
    // The undo again: nothing to do.
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "unsupported", "{msg}");
    assert!(msg.contains("nothing to restore"), "{msg}");
    // Plain git runs the hooks acm keeps off.
    e.git(&r.work, &["reset", "-q", "--keep", &u.to]);
    assert!(ran.exists(), "the hooks are not in effect");
}

/// The restore of the undo is the update again (the same fast-forward,
/// its commits here already), with a counted title; the restore of that
/// undoes it again.
#[test]
fn the_restore_of_the_undo_puts_the_update_back() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    let u = e.updated(&r);
    let undone = e.apply(&e.restore(&u.backup).unwrap()).unwrap();
    assert_eq!(e.head(&r.work), u.from);

    // A change of a tracked file stops it first: a fast-forward is made on
    // clean tracked files only.
    fs::write(r.work.join("skills/b/SKILL.md"), "mine\n").unwrap();
    let (code, msg, files) = refused_files(e.restore(&undone.backup_id));
    assert_eq!(code, "git_dirty", "{msg}");
    assert_eq!(files, ["skills/b/SKILL.md"], "{msg}");
    assert!(
        !msg.contains("skills/b"),
        "the files have a list of their own: {msg}"
    );
    e.git(&r.work, &["checkout", "-q", "--", "skills/b/SKILL.md"]);

    let again = e.restore(&undone.backup_id).unwrap();
    assert_eq!(
        again.title.ja(),
        "バックアップから戻す(×2): 「a」のリポジトリを git で更新する"
    );
    assert_eq!(
        again.title.en(),
        "Restore from backup (×2): Update the repository of “a” with git"
    );
    assert_eq!(
        tail(&again, 6),
        [
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-edit",
            "--no-stat",
            u.to.as_str()
        ]
    );
    assert!(matches!(
        &again.commands[0].expect,
        Expect::GitFastForward { from, to, .. } if *from == u.from && *to == u.to
    ));
    let notes = notes_en(&again);
    let (from7, to7) = (git::short(&u.from), git::short(&u.to));
    assert!(
        notes.contains(&format!(
            "git fast-forwards the branch “main” from {from7} to {to7} again"
        )),
        "{notes}"
    );
    let done = e.apply(&again).unwrap();
    assert_eq!(e.head(&r.work), u.to);
    assert!(r.work.join("skills/a/new.md").is_file());
    let o = done.outcome.unwrap();
    assert_eq!((o.kind, o.to), (OutcomeKind::Updated, Some(to7.clone())));

    let third = e.restore(&done.backup_id).unwrap();
    assert_eq!(
        third.title.en(),
        "Restore from backup (×3): Update the repository of “a” with git"
    );
    assert_eq!(tail(&third, 3), ["reset", "--keep", u.from.as_str()]);
    e.apply(&third).unwrap();
    assert_eq!(e.head(&r.work), u.from);
}

/// What stops the plan of an undo, each with its reason; a refused plan
/// runs and writes nothing.
#[test]
fn what_stops_an_undo() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    let u = e.updated(&r);
    let to7 = git::short(&u.to);
    let w = &r.work;

    // Commits after the update.
    e.commit(w, "skills/a/later.md", "later\n");
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "not_restorable", "{msg}");
    let head7 = git::short(&e.head(w));
    assert!(
        msg.contains(&format!(
            "commits were added to the branch after this backup (HEAD is at {head7})"
        )),
        "{msg}"
    );
    e.git(w, &["reset", "-q", "--keep", &u.to]);

    // Another branch, or none.
    e.git(w, &["checkout", "-q", "-b", "side"]);
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "not_restorable", "{msg}");
    assert!(
        msg.contains("is not on the branch “main” any more"),
        "{msg}"
    );
    e.git(w, &["checkout", "-q", "--detach"]);
    assert_eq!(refusal(e.restore(&u.backup)).0, "not_restorable");
    e.git(w, &["checkout", "-q", "main"]);

    // HEAD moved elsewhere (not after the update's commit).
    e.git(w, &["checkout", "-q", "-b", "elsewhere", &u.from]);
    e.commit(w, "skills/b/x.md", "x\n");
    let elsewhere = e.head(w);
    e.git(w, &["checkout", "-q", "main"]);
    e.git(w, &["reset", "-q", "--keep", &elsewhere]);
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "not_restorable", "{msg}");
    let now7 = git::short(&elsewhere);
    assert!(
        msg.contains(&format!(
            "is at {now7}, not at {to7} where this backup left it"
        )),
        "{msg}"
    );
    e.git(w, &["reset", "-q", "--keep", &u.to]);

    // Another git running.
    let lock = w.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "git_locked", "{msg}");
    fs::remove_file(&lock).unwrap();

    // A change of the person's in a file the undo changes: named.
    let skill = w.join("skills/a/SKILL.md");
    let theirs = fs::read_to_string(&skill).unwrap();
    fs::write(&skill, format!("{theirs}Mine.\n")).unwrap();
    let (code, msg, files) = refused_files(e.restore(&u.backup));
    assert_eq!(code, "git_dirty", "{msg}");
    assert!(
        msg.contains("files the undo changes have uncommitted changes"),
        "{msg}"
    );
    assert_eq!(files, ["skills/a/SKILL.md"]);
    // The same bytes again, at a new time: `status` sees no change, but
    // `--keep` would stop at it; named too, until git looks again.
    write_at_another_time(&skill, &theirs);
    let (code, msg, files) = refused_files(e.restore(&u.backup));
    assert_eq!(code, "git_dirty", "{msg}");
    assert!(
        msg.contains("git sees files the undo changes as touched"),
        "{msg}"
    );
    assert_eq!(files, ["skills/a/SKILL.md"]);
    e.git(w, &["status", "--porcelain"]);

    // A file that is not tracked (an ignored one too) where the undo puts
    // a file back: `--keep` would overwrite the ignored one.
    let old = w.join("skills/a/old.md");
    for ignored in [false, true] {
        let exclude = if ignored { "old.md\n" } else { "" };
        fs::write(w.join(".git/info/exclude"), exclude).unwrap();
        fs::write(&old, "mine\n").unwrap();
        let (code, msg, files) = refused_files(e.restore(&u.backup));
        assert_eq!(code, "not_restorable", "{msg}");
        assert!(
            msg.contains("files that are not tracked are where the undo puts files back"),
            "{msg}"
        );
        assert_eq!(files, ["skills/a/old.md"]);
        assert_eq!(fs::read_to_string(&old).unwrap(), "mine\n");
    }
    fs::remove_file(&old).unwrap();

    // Already undone by hand: nothing to restore.
    e.git(w, &["reset", "-q", "--keep", &u.from]);
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "unsupported", "{msg}");
    e.git(w, &["reset", "-q", "--keep", &u.to]);

    // The working tree is gone.
    let moved = w.with_file_name("moved");
    fs::rename(w, &moved).unwrap();
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "unsupported", "{msg}");
    assert!(msg.contains("the working tree ~/src/work is gone"), "{msg}");
    fs::rename(&moved, w).unwrap();
    assert_eq!(e.head(w), u.to);

    // Records acm does not write.
    let path = e.paths.backups_dir().join(&u.backup).join("manifest.json");
    let good = fs::read(&path).unwrap();
    let mut m: Value = serde_json::from_slice(&good).unwrap();
    m["subject"]["git"] = Value::Null;
    fs::write(&path, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    let (code, msg) = refusal(e.restore(&u.backup));
    assert_eq!(code, "not_restorable", "{msg}");
    let listed = engine::read_backup(&e.paths, &u.backup).unwrap();
    assert!(restore::restorable(&listed).is_err());
    let mut m: Value = serde_json::from_slice(&good).unwrap();
    m["subject"]["git"]["toplevel"] = json!(e.home);
    m["subject"]["git"]["gitDir"] = json!(e.home.join(".git"));
    fs::write(&path, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    assert_eq!(refusal(e.restore(&u.backup)).0, "backup_failed");
    fs::write(&path, &good).unwrap();

    // Through all of it, nothing was run that changes the tree.
    assert_eq!(e.head(w), u.to);
    assert_eq!(e.backups(), 1);
    // A change in a file the undo leaves alone stays (and the plan says so).
    let b = w.join("skills/b/SKILL.md");
    fs::write(&b, "mine\n").unwrap();
    let plan = e.restore(&u.backup).unwrap();
    assert!(
        notes_en(&plan).contains("Uncommitted changes in other files stay in the working tree"),
        "{}",
        notes_en(&plan)
    );
    e.apply(&plan).unwrap();
    assert_eq!(e.head(w), u.from);
    assert_eq!(fs::read_to_string(&b).unwrap(), "mine\n");
}

/// What changes after the plan of an undo stops it before git runs
/// (`stale`, no backup made), or git itself stops (`--keep`) and nothing
/// changes; acm repairs nothing.
#[test]
fn changes_after_the_plan_stop_the_undo() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    let u = e.updated(&r);
    let w = &r.work;

    // A commit.
    let plan = e.restore(&u.backup).unwrap();
    e.commit(w, "skills/b/later.md", "later\n");
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "stale", "{err:?}");
    assert_eq!(e.backups(), 1, "no backup for a plan that did not run");
    e.git(w, &["reset", "-q", "--keep", &u.to]);

    // An ignored file where the undo puts a file back.
    let plan = e.restore(&u.backup).unwrap();
    fs::write(w.join(".git/info/exclude"), "old.md\n").unwrap();
    let old = w.join("skills/a/old.md");
    fs::write(&old, "mine\n").unwrap();
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "stale", "{err:?}");
    assert_eq!(fs::read_to_string(&old).unwrap(), "mine\n");
    assert_eq!((e.head(w), e.backups()), (u.to.clone(), 1));
    fs::remove_file(&old).unwrap();

    // A change in a file the undo changes: git stops, nothing changes.
    let plan = e.restore(&u.backup).unwrap();
    let skill = w.join("skills/a/SKILL.md");
    let mine = format!("{}Mine.\n", fs::read_to_string(&skill).unwrap());
    fs::write(&skill, &mine).unwrap();
    let err = e.apply(&plan).unwrap_err();
    assert_eq!(err.code(), "cli_failed", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(
        msg.contains(
            "git stopped without undoing the update because files it would change have local changes"
        ) && msg.contains("acm has not undone anything"),
        "{msg}"
    );
    assert_eq!(e.head(w), u.to);
    assert_eq!(fs::read_to_string(&skill).unwrap(), mine);
    let list = engine::list_backups(&e.paths);
    let undo = list.iter().find(|m| m.id != u.backup).unwrap();
    assert_eq!(undo.status, "failed");
}

// ---- older versions of acm -------------------------------------------------------------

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
    link_kind: Option<Value>,
    before_digest: String,
    after_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OldToggleSubject {
    asset_name: String,
    harnesses: Vec<acm_core::model::HarnessId>,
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
    let v = Option::<Value>::deserialize(d)?;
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

/// The older versions' restore puts every entry back; with none, it says
/// "nothing to restore" and stops.
fn old_rule_restores_something(m: &OldManifest) -> bool {
    !m.entries.is_empty()
}

/// A git update's backup and its undo's stay in the list of older
/// versions (kinds they know, their Japanese titles), and there they have
/// no entries: the older rule finds nothing to restore and stops.
#[test]
fn older_versions_stop_at_a_git_update() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    let u = e.updated(&r);
    let undone = e.apply(&e.restore(&u.backup).unwrap()).unwrap();
    let read = |id: &str| -> OldManifest {
        let p = e.paths.backups_dir().join(id).join("manifest.json");
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    };
    let update = read(&u.backup);
    assert!(matches!(update.kind, OldPlanKind::Toggle));
    assert_eq!(update.subject, None, "an update is not a subject they know");
    assert_eq!(update.title, "「a」のリポジトリを git で更新する");
    assert_eq!(update.commands, ["git"]);
    assert!(!old_rule_restores_something(&update));

    let undo = read(&undone.backup_id);
    assert!(matches!(undo.kind, OldPlanKind::Restore));
    assert_eq!(
        undo.subject,
        Some(OldSubject::Restore {
            of_id: Some(u.backup.clone()),
            base: None,
            depth: 1,
            legacy_title: Some("「a」のリポジトリを git で更新する".into()),
        })
    );
    assert_eq!(undo.title, "「a」の git の更新を取り消す");
    assert!(!old_rule_restores_something(&undo));
    // The new acm's rule for entries alone says the same.
    for id in [&u.backup, &undone.backup_id] {
        let m = engine::read_backup(&e.paths, id).unwrap();
        let err = engine::restore_entries(&e.paths, id, &m).unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }
    // The remote was never written to.
    assert_eq!(e.head(&r.up), u.to);
}

// ---- what the review found (P5 stage 2) ---------------------------------------------------

impl GitHome {
    /// The remote's `other` clone gets what `change` does to it, as one
    /// commit, pushed; acm plans the update of `a` and applies it.
    fn update_with(&self, r: &Repos, change: &dyn Fn(&Path)) -> (Plan, Updated) {
        let from = self.head(&r.work);
        change(&r.other);
        self.git(&r.other, &["add", "-A"]);
        self.git(&r.other, &["commit", "-q", "-m", "change"]);
        self.git(&r.other, &["push", "-q"]);
        let to = self.head(&r.other);
        let plan = self.plan_update();
        let applied = self.apply(&plan).unwrap();
        assert_eq!(self.head(&r.work), to);
        (
            plan,
            Updated {
                backup: applied.backup_id,
                from,
                to,
            },
        )
    }
}

fn cautions_en(p: &Plan) -> String {
    p.update
        .as_ref()
        .map(|u| {
            u.cautions
                .iter()
                .map(|c| c.en().to_string())
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

/// The upstream stops tracking a file and ignores it; the person writes
/// their own (ignored) file there. The undo would put the tracked file
/// back over it (`reset --keep` overwrites ignored files): refused for
/// every name git keeps, a `~` and a digit or an invisible joiner too
/// (W-1: such names are not left unchecked).
#[test]
fn the_undo_never_overwrites_an_ignored_file_whatever_its_name() {
    for name in ["notes~1.md", "e\u{200D}moji.md", "plain.md"] {
        let Some(e) = git_home() else { return };
        let r = e.repos();
        let rel = format!("skills/a/{name}");
        e.commit(&r.work, &rel, "upstream notes\n");
        e.git(&r.work, &["push", "-q"]);
        e.git(&r.other, &["pull", "-q", "--ff-only"]);
        let (_, u) = e.update_with(&r, &|other| {
            fs::remove_file(other.join(&rel)).unwrap();
            fs::write(other.join("skills/a/.gitignore"), format!("{name}\n")).unwrap();
        });
        fs::write(r.work.join(&rel), "MY PRIVATE NOTES\n").unwrap();
        let status = e.git(&r.work, &["status", "--porcelain", "--ignored"]);
        assert!(status.contains("!!"), "{name}: {status}");
        let (code, msg, files) = refused_files(e.restore(&u.backup));
        assert_eq!(code, "not_restorable", "{name}: {msg}");
        assert_eq!(files.len(), 1, "{name}: {files:?}");
        assert!(files[0].starts_with("skills/a/"), "{files:?}");
        assert_eq!(
            fs::read_to_string(r.work.join(&rel)).unwrap(),
            "MY PRIVATE NOTES\n",
            "{name}"
        );
        assert_eq!(e.head(&r.work), u.to);
    }
}

/// What the same `reset --keep` removes is not in the way of what it puts
/// back (W-5): a tracked file that became a folder, a folder that became
/// a file, a name whose case alone changed. The update's confirmation
/// does not name them as files in the way either, and both directions go
/// through.
#[test]
fn the_undo_of_a_change_of_type_or_case_goes_through() {
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        fn(&Path),
    );
    let cases: [Case; 3] = [
        (
            "file becomes a folder",
            &[("skills/a/x", "file x\n")],
            |o| {
                fs::remove_file(o.join("skills/a/x")).unwrap();
                fs::create_dir_all(o.join("skills/a/x")).unwrap();
                fs::write(o.join("skills/a/x/y.md"), "y\n").unwrap();
            },
        ),
        (
            "folder becomes a file",
            &[("skills/a/x/y.md", "y\n"), ("skills/a/x/z.md", "z\n")],
            |o| {
                fs::remove_dir_all(o.join("skills/a/x")).unwrap();
                fs::write(o.join("skills/a/x"), "file x\n").unwrap();
            },
        ),
        ("case only", &[("skills/a/Readme.md", "readme\n")], |o| {
            fs::rename(o.join("skills/a/Readme.md"), o.join("skills/a/README.md")).unwrap();
        }),
    ];
    for (what, files, change) in cases {
        let Some(e) = git_home() else { return };
        let r = e.repos();
        for (f, t) in files {
            e.commit(&r.work, f, t);
        }
        e.git(&r.work, &["push", "-q"]);
        e.git(&r.other, &["pull", "-q", "--ff-only"]);
        let (plan, u) = e.update_with(&r, &|o| {
            change(o);
            // A rename of case only is one git sees as such.
            if what == "case only" {
                e.git(o, &["rm", "-q", "--cached", "skills/a/Readme.md"]);
            }
        });
        let cautions = cautions_en(&plan);
        assert!(
            !cautions.contains("git stops without overwriting them"),
            "{what}: {cautions}"
        );
        assert_eq!(e.git(&r.work, &["status", "--porcelain"]), "", "{what}");
        let undo = e
            .restore(&u.backup)
            .unwrap_or_else(|err| panic!("{what}: {err:?}"));
        e.apply(&undo).unwrap();
        assert_eq!(e.head(&r.work), u.from, "{what}");
        assert_eq!(e.git(&r.work, &["status", "--porcelain"]), "", "{what}");
        for (f, t) in files {
            assert_eq!(fs::read_to_string(r.work.join(f)).unwrap(), *t, "{what}");
        }
    }
}

/// A folder of the person's own in the folder that becomes a file is in
/// the way: the undo is refused and nothing of theirs is touched.
#[test]
fn a_file_of_the_persons_in_a_folder_the_undo_removes_is_in_the_way() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    e.commit(&r.work, "skills/a/x", "file x\n");
    e.git(&r.work, &["push", "-q"]);
    e.git(&r.other, &["pull", "-q", "--ff-only"]);
    let (_, u) = e.update_with(&r, &|o| {
        fs::remove_file(o.join("skills/a/x")).unwrap();
        fs::create_dir_all(o.join("skills/a/x")).unwrap();
        fs::write(o.join("skills/a/x/y.md"), "y\n").unwrap();
    });
    fs::write(r.work.join(".git/info/exclude"), "mine.log\n").unwrap();
    fs::write(r.work.join("skills/a/x/mine.log"), "mine\n").unwrap();
    let (code, msg, files) = refused_files(e.restore(&u.backup));
    assert_eq!(code, "not_restorable", "{msg}");
    assert_eq!(files, ["skills/a/x"]);
    assert_eq!(
        fs::read_to_string(r.work.join("skills/a/x/mine.log")).unwrap(),
        "mine\n"
    );
}

/// The undo and its restore follow the rules of a new update (W-3, W-6):
/// no tree that holds a folder of a harness (here `$CODEX_HOME`, moved
/// into it after the update), and nothing written through a junction.
#[test]
fn the_undo_and_its_restore_keep_the_rules_of_an_update() {
    let Some(e) = git_home() else { return };
    let r = e.repos();
    e.commit(&r.work, "codex/config.toml", "model = \"x\"\n");
    e.git(&r.work, &["push", "-q"]);
    e.git(&r.other, &["pull", "-q", "--ff-only"]);
    let u = e.updated(&r);
    let moved = Paths::from_home(&e.home).with_codex_home(r.work.join("codex"));
    let err = engine::plan_restore(&moved, &u.backup).unwrap_err();
    assert_eq!(err.code(), "not_restorable", "{err:?}");
    let msg = err.problem().message().en().to_string();
    assert!(msg.contains("~/src/work/codex"), "{msg}");
    // A plan made before, applied after the move: refused right before.
    let undo = e.restore(&u.backup).unwrap();
    let err = engine::apply(&moved, &undo, &Hooks::default()).unwrap_err();
    assert_eq!(err.code(), "not_restorable", "{err:?}");
    assert_eq!(e.head(&r.work), u.to);
    let undone = e.apply(&undo).unwrap();
    assert_eq!(e.head(&r.work), u.from);
    // The update again (a fast-forward) is refused the same way.
    let err = engine::plan_restore(&moved, &undone.backup_id).unwrap_err();
    assert_eq!(err.code(), "not_restorable", "{err:?}");

    // A junction on the way to a file the update again would add.
    let outside = e.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let a = r.work.join("skills/a");
    let real = e.root.join("real-a");
    fs::rename(&a, &real).unwrap();
    junction::create(&real, &a).unwrap();
    let (code, msg, files) = refused_files(e.restore(&undone.backup_id));
    assert_eq!(code, "not_restorable", "{msg}");
    assert!(msg.contains("links or junctions"), "{msg}");
    assert_eq!(files, ["skills/a"]);
    assert!(!real.join("new.md").exists());
}
