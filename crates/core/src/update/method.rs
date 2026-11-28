//! Which way an asset is checked and updated (P5), decided from what the
//! scan found ([`crate::model::UpdateFacts`]) without the network and
//! without starting a program: the lock file of the skills tool, a git
//! working tree behind a link, an installed plugin, or the plugin an item
//! comes with. It fills [`crate::model::Asset::update_info`]: the method,
//! whether acm can check and update it (and why not), the installed
//! version, what a check asks over the network and the command the person
//! can run themselves.
//!
//! This is the skeleton of the foundation (unit F): no asset gets a method
//! yet, so the list is as it was before P5.

use crate::model::AssetsResponse;
use crate::paths::Paths;

/// Fills the update info of every asset of a scan. (Skeleton: nothing.)
pub fn annotate(_resp: &mut AssetsResponse, _paths: &Paths) {}
