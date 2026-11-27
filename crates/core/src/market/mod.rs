//! Read-only marketplace browsing (P3).
//!
//! Five independent sources ([`SourceId`]): the official MCP Registry, the
//! plugin marketplaces registered in Claude Code, Copilot and Codex, and skill
//! repositories on GitHub. Each source runs on its own; a failure becomes that
//! source's status and messages, never an error of the whole listing.
//!
//! Local copies are read before the network (Claude Code's marketplace clones
//! and catalog, Copilot's marketplace cache, Codex's local marketplaces). The
//! network is used only through [`net::Fetch`] (allow-listed hosts, https,
//! size and time limits) and [`cache::Cache`] (24 hours, ETag, stale copies on
//! failure). Nothing is installed and nothing outside `~/.acm/cache` is
//! written. Every string from a listing goes through [`text`].

pub mod cache;
pub mod installed;
pub mod model;
pub mod net;
mod plugins;
mod registry;
mod skills;
pub mod text;

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::model::AssetsResponse;
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::util::{Display, asset_id, iso8601};
use crate::text::Text;
use cache::{Cache, Cached, Got};
use installed::Index;
use model::{
    Limited, MarketDetail, MarketItem, MarketResponse, Origin, SourceId, SourceState, SourceStatus,
};
use net::Fetch;

pub use registry::{API_VERSION as REGISTRY_API_VERSION, MAX_PAGES as REGISTRY_MAX_PAGES};
pub use skills::DEFAULT_REPOS as DEFAULT_SKILL_REPOS;

/// Largest local marketplace file read.
const MAX_LOCAL_BYTES: u64 = 16 * 1024 * 1024;

/// Everything one load needs.
pub(crate) struct Ctx<'a, F: Fetch> {
    pub paths: &'a Paths,
    pub fetcher: &'a F,
    pub fs: SafeFs,
    pub cache: Cache,
    pub index: Index,
    pub display: Display,
    pub now: SystemTime,
    pub force: bool,
}

impl<F: Fetch> Ctx<'_, F> {
    /// Reads and parses a local JSON file. `Ok(None)` when it is missing.
    pub fn local_json(&self, path: &Path) -> Result<Option<Value>, String> {
        match self.fs.read_all(path, MAX_LOCAL_BYTES) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|_| {
                format!(
                    "{} を読めませんでした(JSON の形式が正しくありません)",
                    self.display.path(path)
                )
            }),
            Err(ReadError::NotFound) => Ok(None),
            Err(ReadError::Denied) => Err(format!(
                "{} は読みません(認証情報の可能性があるため)",
                self.display.path(path)
            )),
            Err(_) => Err(format!("{} を読めませんでした", self.display.path(path))),
        }
    }

    pub async fn fetch(&self, source: SourceId, url: &str) -> Result<Cached, net::FetchError> {
        self.cache
            .fetch(self.fetcher, source.slug(), url, self.now, self.force)
            .await
    }
}

/// ISO 8601 of Unix seconds.
pub(crate) fn iso(secs: u64) -> Option<String> {
    iso8601(UNIX_EPOCH + Duration::from_secs(secs))
}

/// Modification time of a local file, in Unix seconds.
pub(crate) fn mtime_secs(p: &Path) -> Option<u64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(cache::unix(t))
}

/// Collects the items and the status of one source.
pub(crate) struct Acc {
    id: SourceId,
    pub items: Vec<MarketItem>,
    catalogs: Vec<String>,
    messages: Vec<Text>,
    oldest: Option<u64>,
    origins: Vec<Origin>,
    stale: bool,
    failed: bool,
    pub limited: Option<Limited>,
}

impl Acc {
    pub fn new(id: SourceId) -> Self {
        Self {
            id,
            items: Vec::new(),
            catalogs: Vec::new(),
            messages: Vec::new(),
            oldest: None,
            origins: Vec::new(),
            stale: false,
            failed: false,
            limited: None,
        }
    }

    fn origin(&mut self, o: Origin, at: Option<u64>) {
        if !self.origins.contains(&o) {
            self.origins.push(o);
        }
        if let Some(t) = at {
            self.oldest = Some(self.oldest.map_or(t, |x| x.min(t)));
        }
    }

    /// A catalog read from the local disk.
    pub fn disk(&mut self, catalog: &str, at: Option<u64>) {
        self.catalogs.push(catalog.to_string());
        self.origin(Origin::Disk, at);
    }

    /// A catalog obtained through the cache.
    pub fn cached(&mut self, catalog: &str, c: &Cached) {
        self.catalogs.push(catalog.to_string());
        let o = match c.got {
            Got::Network => Origin::Network,
            Got::Cache | Got::Stale => Origin::Cache,
        };
        self.origin(o, Some(c.fetched_at));
        if c.got == Got::Stale {
            self.stale = true;
            // The date itself is the status's `fetchedAt` (shown next to it).
            let why = c.note.clone().unwrap_or_default();
            self.messages.push(Text::from(format!(
                "{catalog}: 取得できなかったため、前回の取得分を表示しています。{why}"
            )));
        } else if let Some(n) = &c.note {
            self.messages.push(Text::from(format!("{catalog}: {n}")));
        }
    }

    pub fn fail(&mut self, msg: impl Into<Text>) {
        self.failed = true;
        self.messages.push(msg.into());
    }

    pub fn note(&mut self, msg: impl Into<Text>) {
        self.messages.push(msg.into());
    }

    pub fn finish(self) -> (SourceStatus, Vec<MarketItem>) {
        let mut seen = HashSet::new();
        let items: Vec<MarketItem> = self
            .items
            .into_iter()
            .filter(|i| seen.insert(i.id.clone()))
            .collect();
        let state = if self.catalogs.is_empty() && !self.failed {
            SourceState::None
        } else if self.catalogs.is_empty() {
            SourceState::Error
        } else if self.failed {
            // Read something, but not everything: say so instead of "ok".
            SourceState::Partial
        } else if self.stale {
            SourceState::Stale
        } else {
            SourceState::Ok
        };
        let origin = match self.origins.as_slice() {
            [] => None,
            [o] => Some(*o),
            _ => Some(Origin::Mixed),
        };
        let status = SourceStatus {
            id: self.id,
            name: self.id.name().to_string(),
            kind: self.id.kind(),
            harness: self.id.harness(),
            state,
            origin,
            fetched_at: self.oldest.and_then(iso),
            count: items.len(),
            catalogs: self.catalogs,
            messages: self.messages,
            limited: self.limited,
        };
        (status, items)
    }
}

/// Runs one source and measures it (for the log).
async fn timed(f: impl std::future::Future<Output = Acc>) -> (Acc, Duration) {
    let started = std::time::Instant::now();
    let acc = f.await;
    (acc, started.elapsed())
}

/// Stable, opaque id of a listing.
pub(crate) fn item_id(source: SourceId, catalog: &str, name: &str) -> String {
    asset_id(
        "market",
        &format!(
            "{}|{}|{}",
            source.slug(),
            catalog.to_lowercase(),
            name.to_lowercase()
        ),
    )
}

/// Loads every source (concurrently). `force` skips the 24-hour reuse.
pub async fn load<F: Fetch>(
    paths: &Paths,
    fetcher: &F,
    scan: &AssetsResponse,
    now: SystemTime,
    force: bool,
) -> MarketResponse {
    let fs = SafeFs::new(paths);
    let index = Index::build(paths, &fs, scan);
    let ctx = Ctx {
        paths,
        fetcher,
        fs,
        cache: Cache::new(paths.cache_dir()),
        index,
        display: Display::new(paths.home()),
        now,
        force,
    };
    let (a, b, c, d, e) = tokio::join!(
        timed(registry::load(&ctx)),
        timed(plugins::claude(&ctx)),
        timed(plugins::copilot(&ctx)),
        timed(plugins::codex(&ctx)),
        timed(skills::load(&ctx)),
    );
    let mut sources = Vec::new();
    let mut items = Vec::new();
    for (acc, took) in [a, b, c, d, e] {
        let (s, mut i) = acc.finish();
        log::info!(
            "マーケット {}: {:?}、{} 件、{} ms",
            s.id.slug(),
            s.state,
            s.count,
            took.as_millis()
        );
        sources.push(s);
        items.append(&mut i);
    }
    MarketResponse { sources, items }
}

/// The on-demand part of a listing (skills: the SKILL.md). Items without a
/// detail answer with what the listing already has, without the network.
pub async fn detail<F: Fetch>(
    paths: &Paths,
    fetcher: &F,
    item: &MarketItem,
    now: SystemTime,
) -> MarketDetail {
    let mut d = MarketDetail {
        id: item.id.clone(),
        description: item.description.clone(),
        file: None,
        text: None,
        truncated: false,
        fetched_at: None,
        origin: None,
        message: None,
    };
    if let Some(url) = &item.detail_url {
        let cache = Cache::new(paths.cache_dir());
        match cache
            .fetch(fetcher, item.source.slug(), url, now, false)
            .await
        {
            Ok(c) => {
                skills::fill_detail(&mut d, &c.body);
                d.fetched_at = iso(c.fetched_at);
                d.origin = Some(match c.got {
                    Got::Network => Origin::Network,
                    _ => Origin::Cache,
                });
                if c.got == Got::Stale {
                    d.message = Some(Text::from(format!(
                        "取得できなかったため、前回の取得分を表示しています。{}",
                        c.note.unwrap_or_default()
                    )));
                }
            }
            Err(e) => {
                d.message = Some(Text::from(format!("SKILL.md を取得できませんでした。{e}")));
            }
        }
    }
    d
}
