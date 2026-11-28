//! Shared skills that the skills tool installed from GitHub (P5,
//! `.skill-lock.json`).
//!
//! A check asks GitHub for the file list of the source (one request per
//! repository and ref, reused for 5 minutes) and compares the skill
//! folder's tree sha with the lock's `skillFolderHash`. A plan fetches the
//! files that changed (pinned to the commit, each checked against its blob
//! sha), lists them as file changes of the canonical folder
//! (`Plan::dir_roots`) and edits three values of the lock file last.
//!
//! This is the skeleton of the foundation (unit F): it checks nothing and
//! plans nothing.

use crate::market::net::Fetch;
use crate::model::{Asset, AssetsResponse};
use crate::write::engine::Plan;

use super::state::Store;
use super::{CheckCtx, CheckPart, UpdateError};

/// Checks the lock-file skills `targets` and records what it found in
/// `store`. (Skeleton: nothing.)
pub async fn check<F: Fetch>(
    _ctx: &CheckCtx<'_>,
    _fetcher: Option<&F>,
    _targets: &[&Asset],
    _store: &mut Store,
    _part: &mut CheckPart,
) {
}

/// A plan that updates the lock-file skill `asset`. (Skeleton: refused.)
pub async fn plan<F: Fetch>(
    _ctx: &CheckCtx<'_>,
    _fetcher: Option<&F>,
    _scan: &AssetsResponse,
    _asset: &Asset,
) -> Result<Plan, UpdateError> {
    Err(UpdateError::not_updatable(super::not_yet()))
}
