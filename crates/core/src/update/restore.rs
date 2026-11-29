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
//! A git working tree ([`UpdateMethod::Git`]): no file was copied, the
//! backup's subject records where the update moved `HEAD` (`GitUndo`). Its
//! restore is one git command, run in the toplevel like the update's:
//!
//! - the update's backup, or one an even number of restores deep: the
//!   undo, `git reset --keep <from>` ([`Expect::GitResetKeep`]), only while
//!   `HEAD` is still the update's commit on its branch (nothing was
//!   committed after it). Never `reset --hard`, never `ORIG_HEAD`;
//! - the backup of an undo (an odd number deep): the update again, the
//!   same fast-forward to its commit ([`Expect::GitFastForward`]), only
//!   while `HEAD` is the commit before it and the tracked files are clean.
//!
//! The plan reads the working tree first (as [`super::git`] does, nothing
//! written) and refuses with the reason: the tree is gone, it holds a
//! folder of acm or of a harness (the rule of a new update), another git
//! is running, `HEAD` is on another branch, has commits after it or was
//! moved elsewhere, the commit it goes to is gone, files it writes have a
//! filter, folders on the way to them are links or junctions (git would
//! write outside the tree); when `HEAD` is where the restore goes already,
//! there is nothing to restore. An undo also stops
//! for uncommitted changes in the files it changes, and for those git only
//! sees as touched (`--keep` would stop at both, measured with Git 2.53;
//! they are named), and for files that are not tracked where it puts files
//! back (`--keep` overwrites an ignored one; what the same reset removes,
//! a file that had become a folder or the other way round, or a name
//! whose case alone changed, is not in the way). The update again stops
//! for names at its commit that differ only in case. The files a refusal
//! is about are named in a list of their own. The confirmation says
//! that git rewrites the working tree the links point into, where `HEAD`
//! goes and which files change. Right before the command and after it,
//! [`super::git::precheck`] and [`super::git::verify`] check `HEAD` and the
//! branch again (the plan's starting commit, then where it goes); a failure
//! is not undone.
//!
//! An update by an official CLI cannot be restored by acm ([`restorable`]),
//! nor a git update whose record does not say where it was, nor (stage M)
//! a marketplace's command.
//!
//! Older versions of acm know none of this: they restore such a backup as
//! a switch, the whole lock file included; a git update's backup has no
//! entries, so they find nothing to restore and stop.

use std::path::PathBuf;

use serde_json::Value;

use crate::model::{UpdateCode, UpdateMethod};
use crate::paths::Paths;
use crate::safefs::SafeFs;
use crate::scan::util::Display;
use crate::text::Text;
use crate::text::update::{git_plan, git_restore};
use crate::write::display::MAX_FOLDER_PATHS;
use crate::write::engine::{
    self, BackupEntry, Change, Expect, Format, Manifest, Plan, PlanKind, Role, Snap, WriteError,
};
use crate::write::jsonc_edit::{EditError, Seg};
use crate::write::subject::{GitUndo, LockUndo, Subject, UpdateSubject};
use crate::write::value_ops::{JsonWork, ordered_eq};

use super::git::{self, GitLimits};
use super::{UpdateError, names};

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

/// `Err` with the reason when acm cannot restore the backup `m`: an update
/// by an official CLI (it would disagree with the CLI's own records), or a
/// git update whose record does not say where it was (or not in the shape
/// acm writes). Read from the record only (nothing is started): whether
/// the working tree still allows it is for the plan to find out.
pub fn restorable(m: &Manifest) -> Result<(), Text> {
    // A marketplace's command (stage M): never.
    if let Some(Subject::Market(s)) = &m.subject {
        return Err(crate::market::manage::words::not_restorable(s.action));
    }
    match update_subject(m) {
        Some(u)
            if matches!(
                u.method,
                UpdateMethod::ClaudePlugin | UpdateMethod::CopilotPlugin
            ) =>
        {
            Err(crate::text!(
                "公式の CLI で更新したものは、acm では戻せません(CLI の記録と食い違うため)",
                "acm cannot restore an update made by the official CLI (it would disagree with the CLI’s own records)"
            ))
        }
        Some(u) if u.method == UpdateMethod::Git && git_record(u).is_none() => {
            Err(git_restore::no_record())
        }
        _ => Ok(()),
    }
}

/// The record of a git update ([`GitUndo`]) when it has the shape acm
/// writes: two different commits, a branch name acm passes to git, an
/// absolute toplevel acm can name, and its `.git` folder right in it.
fn git_record(u: &UpdateSubject) -> Option<&GitUndo> {
    u.git.as_ref().filter(|g| {
        git::valid_sha(&g.from)
            && git::valid_sha(&g.to)
            && g.from != g.to
            && git::valid_branch(&g.branch)
            && g.toplevel.is_absolute()
            && g.toplevel.to_str().is_some()
            && names::same(&g.git_dir, &g.toplevel.join(".git"))
    })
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
        paths: Vec::new(),
    })?;
    let Some(u) = update_subject(m) else {
        return engine::restore_entries_holding(paths, id, m, before_holding);
    };
    match (u.method, &u.lock) {
        (UpdateMethod::SkillLock, Some(undo)) => lock_skill(paths, id, m, u, undo, before_holding),
        // One command, no file held: `before_holding` is not called.
        (UpdateMethod::Git, _) => git_tree(paths, id, m, u),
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

/// Where the change a git backup records moved `HEAD` (for the backups
/// list): the working tree, its branch, and the commits before and after.
pub struct GitMoved<'a> {
    pub toplevel: &'a std::path::Path,
    pub branch: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    /// Restoring it is the update again (a fast-forward), not its undo
    /// (`reset --keep`).
    pub restore_forward: bool,
}

/// [`GitMoved`] of the backup `m`. The update's own backup (or one an even
/// number of restores deep) moved `HEAD` forward; the backup of an undo,
/// back. `None` for any other backup, and for a record not in the shape
/// acm writes.
pub fn git_moved(m: &Manifest) -> Option<GitMoved<'_>> {
    let u = update_subject(m).filter(|u| u.method == UpdateMethod::Git)?;
    let g = git_record(u)?;
    let (from, to) = if puts_back(m) {
        (g.to.as_str(), g.from.as_str())
    } else {
        (g.from.as_str(), g.to.as_str())
    };
    Some(GitMoved {
        toplevel: &g.toplevel,
        branch: &g.branch,
        from,
        to,
        restore_forward: puts_back(m),
    })
}

/// `true` when restoring `m` puts its git update back: `m` is the backup of
/// an undo, or of a restore an odd number deep. The update's own backup,
/// and one an even number deep, undo it.
fn puts_back(m: &Manifest) -> bool {
    matches!(&m.subject, Some(Subject::Restore { depth, .. }) if (*depth).max(1) % 2 == 1)
}

/// acm does not restore it, for a reason with its code.
fn refused(code: UpdateCode, reason: Text) -> WriteError {
    refused_paths(code, reason, &[])
}

/// acm does not restore it, for a reason about the files `paths` (named
/// in a list of their own, at most [`MAX_FOLDER_PATHS`]).
fn refused_paths(code: UpdateCode, reason: Text, paths: &[String]) -> WriteError {
    WriteError::Refused {
        code: code.as_str(),
        reason,
        paths: paths.iter().take(MAX_FOLDER_PATHS).cloned().collect(),
    }
}

/// A refusal of the git side (`filters`, `case_collision`) as the
/// restore's.
fn from_update(e: UpdateError) -> WriteError {
    use crate::text::Describe;
    match e {
        UpdateError::Write(w) => w,
        e => {
            let p = e.problem();
            WriteError::Refused {
                code: e.code(),
                reason: p
                    .lines
                    .into_iter()
                    .next()
                    .unwrap_or_else(git_plan::not_a_plan_of_acm),
                paths: p.paths,
            }
        }
    }
}

/// The restore of a git update's backup (see the module docs): starts git
/// in the working tree to read it (blocking), writes nothing.
fn git_tree(paths: &Paths, id: &str, m: &Manifest, u: &UpdateSubject) -> Result<Plan, WriteError> {
    let g = git_record(u).ok_or_else(engine::broken_record)?;
    let top = g.toplevel.as_path();
    // The home, or a folder above it, is not a working tree acm updates.
    if paths
        .git_search_ceilings()
        .iter()
        .any(|c| names::contains(top, c))
    {
        return Err(engine::broken_record());
    }
    let shown = git::shown(paths, top);
    let dot_git = top.join(".git");
    if !top.is_dir() || !dot_git.is_dir() || git::is_link(&dot_git) {
        return Err(WriteError::Unsupported(git_restore::tree_gone(&shown)));
    }
    // The rule of a new update: no tree that holds the settings of acm or
    // of a harness (a folder may have moved into it since).
    if let Some(held) = super::method::toplevel_holds(paths, top) {
        return Err(refused(
            UpdateCode::NotRestorable,
            git_restore::toplevel_holds(&held),
        ));
    }
    let forward = puts_back(m);
    // Where `HEAD` must be, and where the command takes it.
    let (cur, target) = if forward {
        (g.from.as_str(), g.to.as_str())
    } else {
        (g.to.as_str(), g.from.as_str())
    };
    let r = git::Reading::new(paths, top)?;
    let git = r.git(top);
    let limits = GitLimits::default();
    let read_failed = |f: git::Failed| match f.code() {
        UpdateCode::GitTooOld => {
            refused(UpdateCode::GitTooOld, git::code_text(UpdateCode::GitTooOld))
        }
        _ => r.failed(f),
    };
    git::version_ok(&git, limits).map_err(read_failed)?;

    // `HEAD` where the backup left it, on its branch.
    let h = r.head(top)?;
    if h.locked {
        return Err(refused(UpdateCode::GitLocked, git_restore::locked()));
    }
    if h.branch.as_deref() != Some(g.branch.as_str()) {
        return Err(refused(
            UpdateCode::NotRestorable,
            git_restore::other_branch(&shown, &g.branch),
        ));
    }
    if h.head == target {
        return Err(engine::nothing_to_restore());
    }
    if h.head != cur {
        let now = git::short(&h.head);
        let reason = if git::is_ancestor(&git, cur, &h.head, limits).map_err(read_failed)? {
            git_restore::commits_after(&now)
        } else {
            git_restore::moved(&shown, &now, &git::short(cur))
        };
        return Err(refused(UpdateCode::NotRestorable, reason));
    }
    if !git::has_commit(&git, target, limits).map_err(read_failed)? {
        return Err(refused(
            UpdateCode::NotRestorable,
            git_restore::commit_gone(&git::short(target)),
        ));
    }
    if !git::is_ancestor(&git, &g.from, &g.to, limits).map_err(read_failed)? {
        return Err(refused(
            UpdateCode::NotRestorable,
            git_restore::not_in_history(),
        ));
    }

    // The files it writes, and what of the person's is in the way.
    let diff = git::diff(&git, cur, target, limits).map_err(read_failed)?;
    if diff.iter().any(|d| d.path.contains('\u{FFFD}')) {
        return Err(refused(
            UpdateCode::NotRestorable,
            git_plan::name_not_unicode(),
        ));
    }
    let (lfs, filtered) = git::filters(&git, target, &diff, limits).map_err(from_update)?;
    if !lfs.is_empty() {
        return Err(refused_paths(UpdateCode::GitLfs, git_restore::lfs(), &lfs));
    }
    if !filtered.is_empty() {
        return Err(refused_paths(
            UpdateCode::GitFilter,
            git_restore::filter(),
            &filtered,
        ));
    }
    if forward {
        // The update again, as it was made: on clean tracked files only.
        if !h.changed.is_empty() {
            return Err(refused_paths(
                UpdateCode::GitDirty,
                git_restore::dirty_redo(),
                &h.changed,
            ));
        }
        if let Some((a, b)) =
            git::case_collision(&git, target, &diff, limits).map_err(from_update)?
        {
            return Err(refused_paths(
                UpdateCode::NotRestorable,
                git_plan::case_only(&a, &b),
                &[a, b],
            ));
        }
    } else {
        // `--keep` stops at a change in a file it changes: named here first.
        let touched: Vec<String> = h
            .changed
            .iter()
            .filter(|c| diff.iter().any(|d| d.path == **c))
            .cloned()
            .collect();
        if !touched.is_empty() {
            return Err(refused_paths(
                UpdateCode::GitDirty,
                git_restore::dirty_undo(),
                &touched,
            ));
        }
        // ... and at one only touched since git last looked (same bytes,
        // a new time), which `status` does not list.
        let seen: Vec<String> = git::touched(&git, limits)
            .map_err(read_failed)?
            .into_iter()
            .filter(|p| diff.iter().any(|d| d.path == *p))
            .collect();
        if !seen.is_empty() {
            return Err(refused_paths(
                UpdateCode::GitDirty,
                git_restore::touched(),
                &seen,
            ));
        }
    }
    let way = git::way(top, &diff);
    if !way.links.is_empty() {
        return Err(refused_paths(
            UpdateCode::NotRestorable,
            git_restore::through_links(),
            &way.links,
        ));
    }
    if !forward && !way.in_the_way.is_empty() {
        return Err(refused_paths(
            UpdateCode::NotRestorable,
            git_restore::in_the_way(),
            &way.in_the_way,
        ));
    }

    // What the confirmation says besides the command.
    let (now, goes) = (git::short(cur), git::short(target));
    let mut notes = vec![
        git_plan::rewrites_link_target(&shown),
        if forward {
            git_restore::redo_moves(&g.branch, &now, &goes)
        } else {
            git_restore::undo_moves(&g.branch, &now, &goes)
        },
    ];
    if !diff.is_empty() {
        let files: Vec<String> = diff.iter().map(|d| d.path.clone()).collect();
        notes.push(git_restore::files(&git_plan::names(&files)));
    }
    if forward && !way.in_the_way.is_empty() {
        // git stops without overwriting them (`--no-overwrite-ignore`).
        notes.push(git_plan::untracked_in_the_way(&git_plan::names(
            &way.in_the_way,
        )));
    }
    if !forward && !h.changed.is_empty() {
        notes.push(git_restore::others_stay());
    }
    let (toplevel, branch) = (top.to_path_buf(), g.branch.clone());
    let (from, to) = (cur.to_string(), target.to_string());
    let expect = if forward {
        Expect::GitFastForward {
            toplevel,
            branch,
            from,
            to,
        }
    } else {
        Expect::GitResetKeep {
            toplevel,
            branch,
            from,
            to,
        }
    };
    let cmd = git::command(paths, expect, m.asset_id.as_deref().unwrap_or_default())?;
    let subject = Subject::restore_of(id, m.subject.as_ref(), &m.title);
    log::info!(
        "git の更新を{}計画を作りました({now} → {goes}、ファイル {} 件)",
        if forward {
            "もう一度当てる"
        } else {
            "取り消す"
        },
        diff.len()
    );
    Ok(Plan::new(
        PlanKind::Restore,
        subject.title(),
        m.asset_id.clone(),
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        notes,
    )
    .with_subject(subject)
    .with_commands(vec![cmd]))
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
