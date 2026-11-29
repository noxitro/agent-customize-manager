//! The marketplaces each harness has (stage M), read from its files only:
//! no network, no program started, every file through [`SafeFs`], and
//! never Copilot's `config.json`.
//!
//! Two readers use [`read`]: the listing ([`super::load`]: the plugin
//! sources parse each manifest and fetch from GitHub only what has no
//! local copy, then fill the rows' state, plugin count and time) and the
//! plans of [`super::manage`] (which never use the network).
//!
//! The foundation (unit MF) fixes the shapes; the rows themselves are read
//! by unit MR. Until then [`read`] finds none, and the listing is as it was
//! (its sentences and snapshots unchanged).

use std::path::PathBuf;

use serde_json::Value;

use crate::model::HarnessId;
use crate::paths::Paths;
use crate::safefs::SafeFs;
use crate::scan::util::asset_id;
use crate::text::Text;

use super::model::Marketplace;

/// What [`read`] found for one harness.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessCatalogs {
    pub rows: Vec<CatalogRead>,
    /// Notes about the harness as a whole (what acm cannot list there).
    pub notes: Vec<Text>,
}

/// One marketplace as its files say it, before the listing reads its
/// manifest or fetches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRead {
    /// The row, up to the fields the listing fills (state, plugins, time).
    pub row: Marketplace,
    /// The manifest read from a local copy, and where it is.
    pub manifest: Option<(Value, PathBuf)>,
    /// A GitHub marketplace with no local copy: what to fetch.
    pub fetch: Option<CatalogFetch>,
}

/// Where the listing fetches a marketplace with no local copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFetch {
    /// `owner/repo`
    pub repo: String,
    /// The paths of the manifest in the repository, in the harness's order.
    pub candidates: Vec<String>,
}

/// One entry of Copilot's own list (`copilot plugin marketplace list
/// --json`, asked for; parsed by [`super::manage::copilot`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotListed {
    /// Never translated.
    pub name: String,
    /// The source as Copilot shows it (`GitHub: …`, `URL: …`, `Local: …`),
    /// already masked (`mask_url`, `~` paths).
    pub source: String,
    pub is_default: bool,
}

/// The stable id of a row: `asset_id("mkt", "<harness>|<name in lower
/// case>")`. Two names that differ in case only share it (the plans
/// refuse to remove either).
pub fn row_id(harness: HarnessId, name: &str) -> String {
    asset_id(
        "mkt",
        &format!("{}|{}", harness.as_str(), name.to_lowercase()),
    )
}

/// The marketplaces of `harness`, from its files (see the module docs).
/// The skeleton finds none.
pub fn read(paths: &Paths, fs: &SafeFs, harness: HarnessId) -> HarnessCatalogs {
    let _ = (paths, fs, harness);
    HarnessCatalogs::default()
}

/// Lays Copilot's own list over the rows read from its files: the names it
/// lists are marked, a copy it lists becomes a registration
/// ([`super::model::MarketplaceLayer::CliOnly`]), a name only it knows gets
/// a row. The skeleton leaves the rows as they are.
pub fn overlay_copilot(rows: Vec<Marketplace>, list: &[CopilotListed]) -> Vec<Marketplace> {
    let _ = list;
    rows
}
