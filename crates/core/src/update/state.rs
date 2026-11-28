//! `~/.acm/cache/updates.json`: what the update checks found (P5), kept
//! between runs so the list shows it without the network. It holds codes,
//! versions and hashes only, never a sentence (the sentences are made from
//! the codes each time, in both languages).
//!
//! ```json
//! {"version":1,
//!  "github":{"rateLimitedUntil":null},
//!  "lock":{"owner/repo@HEAD":{"checkedAt":"…","top":"<sha>","truncated":false,"folders":{"skills/x":"<tree sha>"},"error":null}},
//!  "git":{"<normalised toplevel>":{"checkedAt":"…","head":"<sha>","branch":"main","remote":"origin","host":"github.com",
//!          "remoteSha":"<sha>","relation":"behind","behind":3,"error":null}},
//!  "plugins":{"<asset id>":{"checkedAt":"…","installed":"1.0.0","latest":"1.1.0","basis":"localCopy","copyDate":"…","error":null}}}
//! ```
//!
//! A record is laid over an asset only when the facts it was made from
//! still hold (the lock's folder hash, the `HEAD`, the installed version):
//! an update made outside acm leaves no stale "outdated" behind.
//!
//! This is the skeleton of the foundation (unit F): nothing is read or
//! written yet, and nothing is laid over the list.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::model::AssetsResponse;
use crate::paths::Paths;
use crate::write::engine::{Applied, Plan};

/// The version of `updates.json` this acm writes.
pub const VERSION: u32 = 1;

/// A larger `updates.json` is read as empty.
pub const MAX_BYTES: u64 = 256 * 1024;

/// A record older than this is shown as from the last check.
pub const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The whole of `updates.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub version: u32,
    #[serde(default)]
    pub github: GithubRecord,
    /// By `owner/repo@ref` (`@HEAD` without a ref).
    #[serde(default)]
    pub lock: BTreeMap<String, LockRecord>,
    /// By the normalised toplevel of the working tree.
    #[serde(default)]
    pub git: BTreeMap<String, GitRecord>,
    /// By asset id.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginRecord>,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            version: VERSION,
            github: GithubRecord::default(),
            lock: BTreeMap::new(),
            git: BTreeMap::new(),
            plugins: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRecord {
    /// acm does not ask GitHub before this time (ISO 8601).
    #[serde(default)]
    pub rate_limited_until: Option<String>,
}

/// One source repository (and ref) of lock-file skills.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockRecord {
    pub checked_at: String,
    /// The `sha` at the top of the tree listing.
    #[serde(default)]
    pub top: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    /// The tree sha of each skill folder (its path in the repository).
    #[serde(default)]
    pub folders: BTreeMap<String, String>,
    /// The code of a failed check ([`crate::model::UpdateCode`] or
    /// `not_found`).
    #[serde(default)]
    pub error: Option<String>,
}

/// How a working tree's `HEAD` relates to its upstream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    Behind,
    Same,
    Ahead,
    Diverged,
    #[default]
    Unknown,
}

/// One git working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRecord {
    pub checked_at: String,
    /// `HEAD` when it was checked (the fingerprint).
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    /// The remote's host only (no user, no path).
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub remote_sha: Option<String>,
    #[serde(default)]
    pub relation: Relation,
    #[serde(default)]
    pub behind: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
}

/// What a plugin's newer version was compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Basis {
    /// The harness's local copy of the marketplace.
    #[default]
    LocalCopy,
    /// The official CLI's own answer (after an update by it).
    Cli,
}

/// One installed plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRecord {
    pub checked_at: String,
    /// The installed version when it was checked (the fingerprint).
    #[serde(default)]
    pub installed: Option<String>,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub basis: Basis,
    /// When the local copy of the marketplace was written.
    #[serde(default)]
    pub copy_date: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Store {
    /// The stored checks. Read leniently: a missing, broken, too large or
    /// other-version file is an empty store. (Skeleton: always empty.)
    pub fn load(_paths: &Paths) -> Store {
        Store::default()
    }

    /// Writes the store (a temporary file, then a rename; folders only
    /// under `~/.acm`). (Skeleton: writes nothing.)
    pub fn save(&self, _paths: &Paths) -> std::io::Result<()> {
        Ok(())
    }
}

/// Lays the stored checks over a scan: the state, the versions, the time
/// of the check and why it failed, for the records whose facts still hold
/// (see the module docs). (Skeleton: nothing.)
pub fn overlay(_resp: &mut AssetsResponse, _store: &Store, _now: SystemTime) {}

/// Records the result of an applied update plan (the asset is up to date
/// now). Runs under the same lock as the checks. (Skeleton: nothing.)
pub fn record_applied(_paths: &Paths, _plan: &Plan, _applied: &Applied) {}
