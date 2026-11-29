//! Copilot's marketplaces (stage M): `copilot plugin marketplace add
//! <source>`, `copilot plugin marketplace remove [--force] <name>` and its
//! own list (`copilot plugin marketplace list --json`, a plan too), in
//! `~/.acm/run`. Copilot's CLI may clear the copies of plugins from
//! directory marketplaces on any command (stage M's decision P0-1): every plan
//! says so, and what it cleared is a caution, not a failure.
//!
//! The foundation (unit MF) has the skeleton: no plan is made yet, and a
//! command's check refuses. Unit MP fills it (with the parsing of the
//! list).

use crate::cli::{RunError, RunOutput};
use crate::model::AssetsResponse;
use crate::paths::Paths;
use crate::text::Text;
use crate::write::engine::{CliCommand, Plan, WriteError};

use super::super::catalogs::CopilotListed;
use super::{MarketBefore, MarketExpect, MarketPlanRequest, Verified, words};

/// A plan for `req` (see [`super::plan`]); `held` is the list Copilot
/// answered in the last 10 minutes. The skeleton makes none.
pub fn plan(
    paths: &Paths,
    scan: &AssetsResponse,
    req: &MarketPlanRequest,
    held: Option<&[CopilotListed]>,
) -> Result<Plan, WriteError> {
    let _ = (paths, scan, req, held);
    Err(WriteError::Unsupported(words::not_yet()))
}

/// Copilot's own checks right before the command. The skeleton adds none.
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
/// runner's reason only (unit MP adds what a stopped clone leaves).
pub fn run_failed(paths: &Paths, cmd: &CliCommand, m: &MarketExpect, e: &RunError) -> Text {
    let _ = (cmd, m);
    e.text(paths)
}
