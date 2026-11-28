//! Plugins of Claude Code and Copilot (P5).
//!
//! A check compares the installed version with the one in the harness's
//! local copy of the marketplace (no network, no CLI). A plan runs the
//! official CLI's `plugin update` ([`crate::write::engine::Expect::PluginUpdate`])
//! in the empty `~/.acm/run`; what it changes is checked afterwards and
//! never undone by acm.
//!
//! This is the skeleton of the foundation (unit F): it checks nothing and
//! plans nothing.

use crate::cli::RunOutput;
use crate::model::{Asset, AssetsResponse};
use crate::paths::Paths;
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::state::Store;
use super::{CheckCtx, CheckPart, UpdateError, Verified};

/// What [`precheck`] found before a CLI's update, for [`verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginBefore {}

/// Compares the installed plugins `targets` with the local copies of their
/// marketplaces and records what it found in `store`. (Skeleton: nothing.)
pub fn check(_ctx: &CheckCtx<'_>, _targets: &[&Asset], _store: &mut Store, _part: &mut CheckPart) {}

/// A plan that updates the plugin `asset` with its official CLI.
/// (Skeleton: refused.)
pub fn plan(
    _ctx: &CheckCtx<'_>,
    _scan: &AssetsResponse,
    _asset: &Asset,
) -> Result<Plan, UpdateError> {
    Err(UpdateError::not_updatable(super::not_yet()))
}

/// Right before the CLI runs: the installed record is as planned.
/// (Skeleton: refused.)
pub fn precheck(_paths: &Paths, _cmd: &CliCommand) -> Result<PluginBefore, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}

/// After the CLI ran: its answer and the installed record. (Skeleton:
/// refused.)
pub fn verify(
    _paths: &Paths,
    _cmd: &CliCommand,
    _out: &RunOutput,
    _before: &PluginBefore,
) -> Result<Verified, WriteError> {
    Err(WriteError::Unsupported(super::not_yet()))
}
