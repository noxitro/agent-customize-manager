//! Restoring the backup of an update (P5), and of a restore of one.
//!
//! [`crate::write::engine::plan_restore`] hands every backup whose subject
//! is an update (or the restore of one) to [`plan`].
//!
//! A lock-file skill ([`UpdateMethod::SkillLock`]):
//!
//! - the files of its folder go back as any backup's do (`file` / `absent`);
//! - in the lock file, only the three values of the skill's entry go back
//!   (`skillFolderHash`, `updatedAt`, `commit`), as the backup's copy of
//!   the lock file has them; what changed since in the other entries (the
//!   skills tool updating another skill) stays. A `commit` the update
//!   removed returns to its old place when its neighbours are still there
//!   (the cut is found again in the backup's copy), else at the end of the
//!   entry; either way the three values are the backup's and everything
//!   else is as it is now, key order included;
//! - the folder the update wrote into is declared again
//!   (`Plan::dir_roots`), so a folder that is gone since can be made
//!   again. Folders are never removed: the folders the update added stay,
//!   even when they are empty again.
//!
//! The same holds for the restore of such a restore (it puts the update
//! back): the three values are always those of the backup's copy. Its title
//! counts (`×2`), from the update the subject keeps (`update_base`).
//!
//! An update by an official CLI cannot be restored by acm ([`restorable`]).
//! The undo of a git update comes with the git updates (a later stage).
//!
//! Older versions of acm know none of this: they restore such a backup as
//! a switch, the whole lock file included.

use std::path::PathBuf;

use serde_json::Value;

use crate::model::{UpdateCode, UpdateMethod};
use crate::paths::Paths;
use crate::safefs::SafeFs;
use crate::scan::util::Display;
use crate::text::Text;
use crate::write::engine::{
    self, BackupEntry, Change, Format, Manifest, Plan, PlanKind, Role, Snap, WriteError,
};
use crate::write::jsonc_edit::{EditError, Seg};
use crate::write::subject::{LockUndo, Subject, UpdateSubject};
use crate::write::value_ops::{JsonWork, ordered_eq};

use super::names;

/// The values of a lock entry an update writes, and a restore puts back.
pub const LOCK_VALUES: [&str; 3] = ["skillFolderHash", "updatedAt", "commit"];

/// The update a backup is about: its own subject, or the update that the
/// restore it records put back.
pub fn update_subject(m: &Manifest) -> Option<&UpdateSubject> {
    match &m.subject {
        Some(Subject::Update(u)) => Some(u),
        Some(Subject::Restore {
            update_base: Some(u),
            ..
        }) => Some(u),
        _ => None,
    }
}

/// `Err` with the reason when acm cannot restore the backup `m` (an update
/// by an official CLI: it would disagree with the CLI's own records).
pub fn restorable(m: &Manifest) -> Result<(), Text> {
    match update_subject(m).map(|u| u.method) {
        Some(UpdateMethod::ClaudePlugin | UpdateMethod::CopilotPlugin) => Err(crate::text!(
            "公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)",
            "acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)"
        )),
        _ => Ok(()),
    }
}

/// A plan that restores the backup `id` of an update (see the module
/// docs).
pub fn plan(paths: &Paths, id: &str, m: &Manifest) -> Result<Plan, WriteError> {
    plan_holding(paths, id, m, &|| {})
}

/// [`plan`], calling `before_holding` once, right before the plan keeps
/// its first change ([`engine::plan_restore_holding`]).
pub fn plan_holding(
    paths: &Paths,
    id: &str,
    m: &Manifest,
    before_holding: &dyn Fn(),
) -> Result<Plan, WriteError> {
    restorable(m).map_err(|reason| WriteError::Refused {
        code: UpdateCode::NotRestorable.as_str(),
        reason,
    })?;
    let Some(u) = update_subject(m) else {
        return engine::restore_entries_holding(paths, id, m, before_holding);
    };
    match (u.method, &u.lock) {
        (UpdateMethod::SkillLock, Some(undo)) => lock_skill(paths, id, m, u, undo, before_holding),
        (UpdateMethod::Git, _) => Err(WriteError::Unsupported(super::not_yet())),
        // An update that recorded no lock entry: every file whole, in the
        // folders it declared.
        _ => {
            let roots = roots_of(paths, u)?;
            engine::restore_entries_holding(paths, id, m, before_holding)
                .map(|p| p.with_dir_roots(roots))
        }
    }
}

/// The folders the update declared (`Plan::dir_roots`), checked again: a
/// skill folder right in the shared skill folder. A record that says
/// otherwise is not one acm wrote.
fn roots_of(paths: &Paths, u: &UpdateSubject) -> Result<Vec<PathBuf>, WriteError> {
    let shared = paths.shared_skills();
    let ok = !u.dir_roots.is_empty()
        && u.dir_roots
            .iter()
            .all(|r| r.parent().is_some_and(|p| names::same(p, &shared)));
    if !ok {
        return Err(engine::broken_record());
    }
    Ok(u.dir_roots.clone())
}

/// The restore of a lock-file skill's update (see the module docs).
fn lock_skill(
    paths: &Paths,
    id: &str,
    m: &Manifest,
    u: &UpdateSubject,
    undo: &LockUndo,
    before_holding: &dyn Fn(),
) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    let display = Display::new(paths.home());
    let roots = roots_of(paths, u)?;
    for r in &roots {
        engine::check_path(paths, &fs, r, false)?;
        if !r.is_dir() {
            return Err(WriteError::Unsupported(crate::text!(
                "skill のフォルダー {p} が無いため、戻せません(更新の後に skill が取り除かれたようです)",
                "acm cannot restore it because the skill folder {p} is gone (the skill seems to have been removed after the update)",
                p = display.path(r),
            )));
        }
    }
    let mut changes: Vec<Change> = Vec::new();
    // The first change kept: older plans may go then.
    let keep = |changes: &mut Vec<Change>, c: Change| {
        if changes.is_empty() {
            before_holding();
        }
        changes.push(c);
    };
    let mut lock: Option<&BackupEntry> = None;
    for e in &m.entries {
        if e.role == Role::Config && names::same(&e.path, &undo.file) {
            lock = Some(e);
            continue;
        }
        // Everything else the update wrote is in its folder.
        if e.role != Role::File || !roots.iter().any(|r| names::inside(r, &e.path)) {
            return Err(engine::broken_record());
        }
        if let Some(c) = engine::restore_change(paths, &fs, id, e)? {
            keep(&mut changes, c);
        }
    }
    let mut notes: Vec<Text> = Vec::new();
    // The lock file last, as the update wrote it.
    if let Some(e) = lock
        && let Some(c) = lock_values(paths, &fs, id, e, &undo.key)?
    {
        keep(&mut changes, c);
        notes.push(crate::text!(
            "ロックファイルは、この skill の 3 つの値(skillFolderHash・updatedAt・commit)だけを戻します。ほかの skill の記録はそのままです",
            "In the lock file, acm puts back only this skill’s three values (skillFolderHash, updatedAt, commit). The records of the other skills stay as they are"
        ));
    }
    if changes.is_empty() {
        return Err(engine::nothing_to_restore());
    }
    if !u.created_dirs.is_empty() {
        notes.push(crate::text!(
            "更新で増えたフォルダーは、空になっても残します",
            "The folders the update added stay, even when they are empty"
        ));
    }
    let effects = engine::restore_effects(paths, &changes);
    let subject = Subject::restore_of(id, m.subject.as_ref(), &m.title);
    Ok(Plan::new(
        PlanKind::Restore,
        subject.title(),
        m.asset_id.clone(),
        None,
        changes,
        effects,
        Vec::new(),
        notes,
    )
    .with_subject(subject)
    .with_dir_roots(roots))
}

/// The lock file with the three values of `skills.<key>` put back as the
/// backup's copy (entry `e`) has them, edited in place; `None` when they
/// are so already.
fn lock_values(
    paths: &Paths,
    fs: &SafeFs,
    id: &str,
    e: &BackupEntry,
    key: &str,
) -> Result<Option<Change>, WriteError> {
    let shown = Display::new(paths.home()).path(&e.path);
    engine::check_path(paths, fs, &e.path, false)?;
    // As it was before that write (acm wrote it, so it is strict JSON).
    let Snap::File(old) = engine::backup_state(paths, id, e)? else {
        return Err(engine::broken_record());
    };
    let old = String::from_utf8(old).map_err(|_| engine::broken_record())?;
    let old_value: Value = serde_json::from_str(&old).map_err(|_| engine::broken_record())?;
    let Some(target) = entry_of(&old_value, key).cloned() else {
        return Err(engine::broken_record());
    };
    // As it is now: strict JSON, the skill's entry once, in one case only.
    let now = engine::snap_of(paths, fs, &e.path)?;
    let Snap::File(now_bytes) = &now else {
        return Err(WriteError::Unsupported(crate::text!(
            "ロックファイル {p} が無いため、戻せません",
            "acm cannot restore it because the lock file {p} is gone",
            p = shown,
        )));
    };
    let not_strict = || super::lock::not_strict_json(shown.clone());
    let now_text = std::str::from_utf8(now_bytes).map_err(|_| not_strict())?;
    let now_value: Value = serde_json::from_str(now_text).map_err(|_| not_strict())?;
    let same_case = now_value
        .get("skills")
        .and_then(Value::as_object)
        .map_or(0, |m| {
            m.keys()
                .filter(|k| k.to_lowercase() == key.to_lowercase())
                .count()
        });
    if same_case > 1 {
        return Err(WriteError::Unsupported(crate::text!(
            "ロックファイルに、大文字と小文字だけが違う「{key}」の記録が 2 つ以上あるため、戻せません",
            "acm cannot restore it because the lock file has records of “{key}” that differ only in case",
            key = key,
        )));
    }
    let Some(current) = entry_of(&now_value, key) else {
        return Err(WriteError::Unsupported(crate::text!(
            "ロックファイルに「{key}」の記録が無いため、戻せません(更新の後に取り除かれたようです)",
            "acm cannot restore it because the lock file has no record of “{key}” any more (it seems to have been removed after the update)",
            key = key,
        )));
    };
    let edit_failed = |why: Text| {
        WriteError::Unsupported(crate::text!(
            "ロックファイル {p} の 3 つの値を、その場で戻せません({why})",
            "acm cannot put the three values back in the lock file {p} in place ({why})",
            p = shown,
            why = why,
        ))
    };
    let ef = |e: EditError| edit_failed(e.clause());
    let at = [Seg::key("skills"), Seg::key(key)];
    let mut w = JsonWork::parse(now_text).map_err(ef)?;
    // `commit` first: back at the place the backup's copy has it, when its
    // neighbours are still there (the update cut it from the same text).
    match (target.get("commit"), current.get("commit")) {
        (Some(c), None) => {
            let cut = JsonWork::parse(&old)
                .and_then(|mut o| o.remove(&at, "commit"))
                .map_err(ef)?;
            match cut {
                Some(r) => w.restore(&at, "commit", &r, c.clone()).map_err(ef)?,
                None => w.set(&at, "commit", c.clone()).map_err(ef)?,
            }
        }
        (Some(c), Some(x)) if c != x => w.set(&at, "commit", c.clone()).map_err(ef)?,
        (None, Some(_)) => {
            w.remove(&at, "commit").map_err(ef)?;
        }
        _ => {}
    }
    for k in ["skillFolderHash", "updatedAt"] {
        match (target.get(k), current.get(k)) {
            (Some(v), Some(x)) if v == x => {}
            (Some(v), _) => w.set(&at, k, v.clone()).map_err(ef)?,
            (None, Some(_)) => {
                w.remove(&at, k).map_err(ef)?;
            }
            (None, None) => {}
        }
    }
    // Strict JSON still, the three values the backup's, the rest as now.
    w.check(true).map_err(ef)?;
    let back = entry_of(w.value(), key);
    let three_back = LOCK_VALUES
        .iter()
        .all(|k| back.and_then(|b| b.get(*k)) == target.get(*k));
    if !three_back
        || !ordered_eq(
            &without_values(&now_value, key),
            &without_values(w.value(), key),
        )
    {
        return Err(edit_failed(super::lock::more_than_three()));
    }
    let after = w.text().as_bytes().to_vec();
    if after == *now_bytes {
        return Ok(None);
    }
    let warning = (now.digest() != e.after_digest).then(|| {
        crate::text!(
            "acm が書いた後にも変わっています。戻すのは、この skill の 3 つの値だけです",
            "It has changed since acm wrote it. acm puts back only this skill’s three values"
        )
    });
    Ok(Some(Change {
        path: e.path.clone(),
        before: now,
        after: Snap::File(after),
        format: Format::Json,
        role: Role::Config,
        summary: None,
        warning,
    }))
}

/// `skills.<key>` of a lock file, when it is an object.
fn entry_of<'v>(v: &'v Value, key: &str) -> Option<&'v serde_json::Map<String, Value>> {
    v.get("skills")?.get(key)?.as_object()
}

/// The lock file without the three values of `skills.<key>`.
fn without_values(v: &Value, key: &str) -> Value {
    let mut v = v.clone();
    if let Some(e) = v
        .get_mut("skills")
        .and_then(|s| s.get_mut(key))
        .and_then(Value::as_object_mut)
    {
        for k in LOCK_VALUES {
            e.shift_remove(k);
        }
    }
    v
}
