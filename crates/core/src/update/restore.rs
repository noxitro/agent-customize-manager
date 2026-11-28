//! Restoring the backup of an update (P5), and of a restore of one.
//!
//! [`crate::write::engine::plan_restore`] hands every backup whose subject
//! is an update (or the restore of one) to [`plan`]. The lock-file skills
//! put their files back as any backup does, and the lock file's three
//! values only (the other skills' records stay as they are now); the folder
//! the update wrote into is declared again (`Plan::dir_roots`), so a folder
//! that is gone can be made again. A git update is undone with
//! `git reset --keep`. An update by an official CLI cannot be restored by
//! acm ([`restorable`]).
//!
//! This is the skeleton of the foundation (unit F): every file of the
//! backup is put back whole, as for a switch.

use std::path::PathBuf;

use crate::model::{UpdateCode, UpdateMethod};
use crate::paths::Paths;
use crate::text::Text;
use crate::write::engine::{self, Manifest, Plan, WriteError};
use crate::write::subject::{Subject, UpdateSubject};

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

/// The folders the restore may make again: those the update declared.
fn dir_roots_of(m: &Manifest) -> Vec<PathBuf> {
    update_subject(m)
        .map(|u| u.dir_roots.clone())
        .unwrap_or_default()
}

/// A plan that restores the backup `id` of an update. (Skeleton: every
/// file of the backup put back whole, in the folders the update declared.)
pub fn plan(paths: &Paths, id: &str, m: &Manifest) -> Result<Plan, WriteError> {
    restorable(m).map_err(|reason| WriteError::Refused {
        code: UpdateCode::NotRestorable.as_str(),
        reason,
    })?;
    let roots = dir_roots_of(m);
    engine::restore_entries(paths, id, m).map(|p| p.with_dir_roots(roots))
}
