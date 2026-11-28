//! Skills read through a link whose real folder is in a git working tree
//! (P5).
//!
//! A check asks the remote with `git ls-remote` (nothing is written). A
//! plan fetches the objects only (`--refmap=`, no ref written), shows the
//! commits and files that change, and runs one command:
//! `git merge --ff-only --no-overwrite-ignore <sha>`
//! ([`crate::write::engine::Expect::GitFastForward`]); its undo is
//! `git reset --keep <from>` ([`crate::write::engine::Expect::GitResetKeep`]).
//! Every command gets [`crate::cli::git_args`] and
//! [`crate::paths::Paths::git_env`].
//!
//! This is the skeleton of the foundation (unit F): it checks nothing and
//! plans nothing.

use crate::cli::RunOutput;
use crate::model::{Asset, AssetsResponse};
use crate::paths::Paths;
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::state::Store;
use super::{CheckCtx, CheckPart, UpdateError, Verified};

/// What [`precheck`] found before a git command, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitBefore {}

/// Checks the working trees of `targets` (once per toplevel) and records
/// what it found in `store`. Runs git: blocking. (Skeleton: nothing.)
pub fn check(_ctx: &CheckCtx<'_>, _targets: &[&Asset], _store: &mut Store, _part: &mut CheckPart) {}

/// A plan that fast-forwards the working tree of `asset`. (Skeleton:
/// refused.)
pub fn plan(
    _ctx: &CheckCtx<'_>,
    _scan: &AssetsResponse,
    _asset: &Asset,
) -> Result<Plan, UpdateError> {
    Err(UpdateError::not_updatable(super::not_yet()))
}

/// Right before the merge (or the reset): `HEAD`, the branch and the
/// tracked files are as planned. (Skeleton: refused.)
pub fn precheck(_paths: &Paths, _cmd: &CliCommand) -> Result<GitBefore, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}

/// After the merge (or the reset): `HEAD` is the planned commit, on the
/// same branch. (Skeleton: refused.)
pub fn verify(
    _paths: &Paths,
    _cmd: &CliCommand,
    _out: &RunOutput,
    _before: &GitBefore,
) -> Result<Verified, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}
