//! Restoring the update of a lock-file skill (P5, `update::restore`), in a
//! fake home: the files of its folder go back to the byte, the lock file
//! gets back the three values of the skill only (a `commit` the update
//! removed back in its place), the folder is declared again so a folder
//! that is gone can be made again, and folders are never removed. A restore
//! of the restore puts the update back, with a counted title. Nothing here
//! touches the real profile or the network.

use std::fs;
use std::path::{Path, PathBuf};

use acm_core::model::{UpdateCode, UpdateMethod};
use acm_core::paths::Paths;
use acm_core::update::restore;
use acm_core::write::engine::{
    self, Change, Format, Hooks, Plan, PlanKind, Role, Snap, WriteError,
};
use acm_core::write::jsonc_edit::Seg;
use acm_core::write::subject::{LockUndo, Subject, UpdateSubject};
use acm_core::write::value_ops::{JsonWork, ordered_eq};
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

/// Updates by an official CLI are not restored by acm; the undo of a git
/// update comes later.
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
    assert!(restore::restorable(&m).is_ok());
    assert!(matches!(
        restore::plan(&h.paths, &m.id, &m),
        Err(WriteError::Unsupported(_))
    ));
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
