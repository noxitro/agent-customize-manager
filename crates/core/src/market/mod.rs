//! Read-only marketplace browsing (P3).
//!
//! Five independent sources ([`SourceId`]): the official MCP Registry, the
//! plugin marketplaces registered in Claude Code, Copilot and Codex, and skill
//! repositories on GitHub. Each source runs on its own; a failure becomes that
//! source's status and messages, never an error of the whole listing.
//!
//! Local copies are read before the network (Claude Code's marketplace clones
//! and catalog, Copilot's marketplace cache, Codex's marketplaces;
//! [`catalogs`] says where each is, and each is a row of its source's
//! `markets`). The
//! network is used only through [`net::Fetch`] (allow-listed hosts, https,
//! size and time limits) and [`cache::Cache`] (24 hours, ETag, stale copies on
//! failure). Nothing is installed and nothing outside `~/.acm/cache` is
//! written. Every string from a listing goes through [`text`].
//!
//! The sentences of a source's status (`messages`) and of a detail are
//! [`Text`]s in both languages. A sentence about one catalog starts with its
//! name (`about`); the screen's buttons are never named in them.

pub mod cache;
pub mod catalogs;
pub mod installed;
pub mod manage;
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

use crate::model::{AssetsResponse, CliState, HarnessId};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};
use crate::scan::util::{Display, asset_id, iso8601};
use crate::text::{Localize, Text, common};
use crate::write::engine::CliCommand;
use cache::{Cache, Cached, Got};
use installed::Index;
use manage::copilot::ListAnswer;
use model::{
    Limited, MarketCli, MarketDetail, MarketItem, MarketResponse, Marketplace, Origin, SourceId,
    SourceState, SourceStatus,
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
    /// Reads and parses a local JSON file. `Ok(None)` when it is missing;
    /// the error names the file (`~` form).
    pub fn local_json(&self, path: &Path) -> Result<Option<Value>, Text> {
        let shown = || self.display.path(path);
        match self.fs.read_all(path, MAX_LOCAL_BYTES) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|_| common::invalid_json(&shown(), "JSON")),
            Err(ReadError::NotFound) => Ok(None),
            Err(ReadError::Denied) => Err(common::read_denied(&shown())),
            Err(_) => Err(common::read_failed(&shown())),
        }
    }

    pub async fn fetch(&self, source: SourceId, url: &str) -> Result<Cached, net::FetchError> {
        self.cache
            .fetch(self.fetcher, source.slug(), url, self.now, self.force)
            .await
    }
}

/// A sentence about one catalog of a source: `{catalog}: {what}`.
pub(crate) fn about<T: Localize + ?Sized>(catalog: &str, what: &T) -> Text {
    crate::text!(
        "{catalog}: {what}",
        "{catalog}: {what}",
        catalog = catalog,
        what = what,
    )
}

/// The previous copy is shown because the network could not be used
/// (`why`, when known).
fn previous_copy(why: Option<&Text>) -> Text {
    match why {
        Some(why) => crate::text!(
            "取得できなかったため、前回の取得分を表示しています。{why}",
            "Could not fetch it, so the previous copy is shown. {why}",
            why = why,
        ),
        None => crate::text!(
            "取得できなかったため、前回の取得分を表示しています。",
            "Could not fetch it, so the previous copy is shown."
        ),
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
    /// The marketplaces of a plugin source, one row each (stage M).
    pub markets: Vec<Marketplace>,
    /// Notes about the harness as a whole.
    notes: Vec<Text>,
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
            markets: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// A note about the harness as a whole: in the source's messages as
    /// before, and on its own for the marketplaces' screen.
    pub fn harness_note(&mut self, msg: Text) {
        self.notes.push(msg.clone());
        self.note(msg);
    }

    /// The row of the marketplace `name` (compared without case): the last
    /// one added, when two names differ in case only.
    fn row_mut(&mut self, name: &str) -> Option<&mut Marketplace> {
        let key = name.to_lowercase();
        self.markets
            .iter_mut()
            .rev()
            .find(|m| m.name.to_lowercase() == key)
    }

    /// Something about the marketplace `name` could not be read: said in
    /// the source's messages as before (`{name}: {what}`), and in its row
    /// without the name in front.
    pub fn row_fail(&mut self, name: &str, msg: Text) {
        self.fail(about(name, &msg));
        if let Some(r) = self.row_mut(name) {
            r.messages.push(msg);
        }
    }

    /// A note about the marketplace `name`, in both places as
    /// [`Acc::row_fail`] puts it.
    pub fn row_note(&mut self, name: &str, msg: Text) {
        self.note(about(name, &msg));
        if let Some(r) = self.row_mut(name) {
            r.messages.push(msg);
        }
    }

    /// What [`catalogs::read`] says about the marketplace `name`: a whole
    /// sentence goes to both places as it is, the others as
    /// [`Acc::row_fail`] and [`Acc::row_note`] put them.
    pub fn row_say(&mut self, name: &str, say: catalogs::Say) {
        match (say.whole, say.fails) {
            (false, true) => self.row_fail(name, say.text),
            (false, false) => self.row_note(name, say.text),
            (true, fails) => {
                if fails {
                    self.fail(say.text.clone());
                } else {
                    self.note(say.text.clone());
                }
                if let Some(r) = self.row_mut(name) {
                    r.messages.push(say.text);
                }
            }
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
            self.messages
                .push(about(catalog, &previous_copy(c.note.as_ref())));
        } else if let Some(n) = &c.note {
            self.messages.push(about(catalog, n));
        }
    }

    /// Something could not be read: the source is not complete.
    pub fn fail(&mut self, msg: Text) {
        self.failed = true;
        self.messages.push(msg);
    }

    /// Worth saying, but the source is complete without it.
    pub fn note(&mut self, msg: Text) {
        self.messages.push(msg);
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
            markets: self.markets,
            add: None,
            cli_list: None,
            notes: self.notes,
            detected: None,
            cli: None,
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
    for (mut acc, took) in [a, b, c, d, e] {
        let mut found = None;
        let mut cli = None;
        let mut add = None;
        // A marketplace is removed by its harness's CLI only.
        if let Some(h) = acc.id.harness() {
            let state = match h {
                HarnessId::Claude => scan.cli.claude,
                HarnessId::Copilot => scan.cli.copilot,
                HarnessId::Codex => scan.cli.codex,
                _ => CliState::Missing,
            };
            catalogs::apply_cli_state(acc.markets.iter_mut(), h, state);
            add = catalogs::add_info(h, state);
            found = scan
                .harnesses
                .iter()
                .find(|x| x.id == h)
                .map(|x| x.detected);
            if state == CliState::Ready {
                cli = manage::program_of(h).and_then(|program| cli_shown(paths, program));
            }
        }
        let (mut s, mut i) = acc.finish();
        s.detected = found;
        s.cli = cli;
        s.add = add;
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

/// Lays Copilot's own list, asked for and still held by the server, over
/// the rows of its source in a listing just loaded (and says when it was
/// asked, or why there is no list). `state` is the scan's of Copilot's CLI.
/// Reads files only: no network, no program started.
pub fn lay_copilot_list(
    paths: &Paths,
    res: &mut MarketResponse,
    answer: &ListAnswer,
    state: CliState,
) {
    let Some(source) = res
        .sources
        .iter_mut()
        .find(|s| s.id == SourceId::CopilotPlugins)
    else {
        return;
    };
    source.cli_list = Some(answer.info());
    let Ok(list) = &answer.result else {
        return;
    };
    let guard = catalogs::CopilotGuard::read(paths, &SafeFs::new(paths));
    let rows = std::mem::take(&mut source.markets);
    source.markets = catalogs::overlay_copilot(rows, list, &guard);
    catalogs::apply_cli_state(source.markets.iter_mut(), HarnessId::Copilot, state);
}

/// The file the command `program` resolves to, as the marketplaces' screen
/// shows it. Files only: nothing is started.
fn cli_shown(paths: &Paths, program: &str) -> Option<MarketCli> {
    let spec = crate::cli::resolve_in(program, &paths.cli_search()).ok()?;
    let (resolved, runner) = CliCommand::launch_shown(paths, &spec);
    Some(MarketCli { resolved, runner })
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
                    d.message = Some(previous_copy(c.note.as_ref()));
                }
            }
            Err(e) => {
                d.message = Some(crate::text!(
                    "SKILL.md を取得できませんでした。{e}",
                    "Could not fetch SKILL.md. {e}",
                    e = e,
                ));
            }
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{
        InstalledCount, MarketFacts, MarketSourceKind, MarketplaceLayer, MarketplaceSource,
        MarketplaceState,
    };

    fn row(name: &str) -> Marketplace {
        Marketplace {
            id: catalogs::row_id(HarnessId::Claude, name),
            harness: HarnessId::Claude,
            name: name.into(),
            source: MarketplaceSource {
                kind: MarketSourceKind::Github,
                shown: "owner/repo".into(),
                git_ref: None,
                sub: None,
            },
            plugins: Some(1),
            installed: InstalledCount::default(),
            owner: None,
            state: MarketplaceState::Ok,
            fetched_at: None,
            fetched_basis: None,
            default: false,
            auto_update: None,
            layer: MarketplaceLayer::User,
            cli_listed: None,
            removable: false,
            reason: None,
            by_hand: None,
            manual: None,
            caution: None,
            messages: Vec::new(),
            facts: MarketFacts::default(),
        }
    }

    /// A row's sentence goes to the source's messages as before (with the
    /// name in front) and to the row without it; a failure makes the
    /// source partial.
    #[test]
    fn row_sentences_go_to_both_places() {
        let mut acc = Acc::new(SourceId::ClaudePlugins);
        acc.disk("Tools", None);
        acc.markets.push(row("Tools"));
        let what = crate::text!("読めません", "It cannot be read");
        acc.row_fail("tools", what.clone());
        acc.row_note("other", crate::text!("注記", "A note"));
        let (s, _) = acc.finish();
        assert_eq!(s.state, SourceState::Partial);
        assert_eq!(s.messages[0].en(), "tools: It cannot be read");
        assert_eq!(s.messages[1].en(), "other: A note");
        assert_eq!(s.markets[0].messages, vec![what]);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["markets"][0]["name"], "Tools");
        assert!(v["markets"][0].get("facts").is_none(), "{v}");
        assert!(v.get("add").is_none() && v.get("cliList").is_none(), "{v}");
    }

    /// Without rows, the status is what it was before stage M.
    #[test]
    fn a_source_without_rows_keeps_its_shape() {
        let (s, _) = Acc::new(SourceId::CodexPlugins).finish();
        let v = serde_json::to_value(&s).unwrap();
        for k in ["markets", "add", "cliList", "notes", "detected", "cli"] {
            assert!(v.get(k).is_none(), "{k}: {v}");
        }
    }
}
