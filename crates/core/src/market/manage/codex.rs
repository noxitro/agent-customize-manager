//! Codex's marketplaces (stage M): `codex plugin marketplace add <source>
//! [--ref <ref>] --json` and `codex plugin marketplace remove <name>
//! --json`, in `~/.acm/run`. The CLI is the one on `PATH` only
//! (the decision M1 of stage M), and never "moved" (acm follows `CODEX_HOME`).
//!
//! The foundation (unit MF) has the skeleton: no plan is made yet, and a
//! command's check refuses. Unit MX fills it.

use crate::cli::{RunError, RunOutput};
use crate::model::AssetsResponse;
use crate::paths::Paths;
use crate::text::Text;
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

/// Codex's own checks right before the command. The skeleton adds none.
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

/// Why the command did not run to its end. The skeleton gives the
/// runner's reason only (unit MX adds what a stopped clone leaves).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, m: &MarketExpect, e: &RunError) -> Text {
    let _ = (cmd, m);
    e.text(paths)
}
