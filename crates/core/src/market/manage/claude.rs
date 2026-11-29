//! Claude Code's marketplaces (stage M): `claude plugin marketplace add
//! --scope user --json -- <source>` and `claude plugin marketplace remove
//! --json -- <name>`, in `~/.acm/run`.
//!
//! The foundation (unit MF) has the skeleton: no plan is made yet, and a
//! command's check refuses. Unit MC fills it.

use crate::cli::RunOutput;
use crate::model::AssetsResponse;
use crate::paths::Paths;
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::{MarketBefore, MarketExpect, MarketPlanRequest, Verified, words};

/// A plan for `req` (see [`super::plan`]). The skeleton makes none.
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
) -> Result<Plan, WriteError> {
    let _ = (paths, scan, req);
    Err(WriteError::Unsupported(words::not_yet()))
}

/// Claude Code's own checks right before the command (the row and its
/// dependents as planned). The skeleton adds none.
pub fn precheck(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    before: &MarketBefore,
) -> Result<(), WriteError> {
    let _ = (paths, cmd, m, before);
    Ok(())
}

/// What the command left. The skeleton refuses: nothing is taken for a
/// success unchecked.
pub fn verify(
    paths: &Paths,
    cmd: &CliCommand,
    m: &MarketExpect,
    out: &RunOutput,
    before: &MarketBefore,
) -> Result<Verified, WriteError> {
    let _ = (paths, cmd, m, out, before);
    Err(WriteError::Unsupported(words::not_yet()))
}
