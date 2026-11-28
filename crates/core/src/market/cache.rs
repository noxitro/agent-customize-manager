//! Response cache under `~/.acm/cache/<source>/` (follows `ACM_HOME`).
//!
//! One JSON file per fetched URL holds the body, its validators (ETag /
//! Last-Modified) and when it was last confirmed. Within [`TTL`] (or the
//! age a caller asks for, [`Cache::fetch_within`]) a cached copy is used
//! without asking the network; after that, or on a manual refresh, a
//! conditional request decides. When the network fails, the previous copy
//! is used and its date is shown; the failure itself is kept with it
//! ([`Cached::error`]), so a caller can tell a rate limit from a broken
//! connection. Files are written to a temporary name first and then
//! renamed over the old one.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::net::{Fetch, FetchError, FetchOutcome, FetchRequest, Rate};
use crate::scan::util::asset_id;
use crate::text::{Text, common};

/// How long a copy is used without asking the network again.
pub const TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// A copy that never needs asking again (an answer pinned to a git object
/// id does not change).
pub const FOREVER: Duration = Duration::MAX;

/// Cache files larger than this are ignored (a response is at most 5 MB).
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

/// One cached response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub url: String,
    /// Seconds since the Unix epoch when the body was last confirmed current.
    pub fetched_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    pub body: String,
}

/// Where a body came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Got {
    /// Fetched (or confirmed by a 304) just now.
    Network,
    /// Cached copy still within [`TTL`].
    Cache,
    /// Cached copy used because the network failed.
    Stale,
}

/// A body and its provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cached {
    pub body: String,
    pub fetched_at: u64,
    pub got: Got,
    /// Why the network could not be used (for [`Got::Stale`]), or a failure
    /// to save the cache.
    pub note: Option<Text>,
    /// The failure that made it [`Got::Stale`].
    pub error: Option<FetchError>,
    /// GitHub's rate limit as the answer said it ([`Got::Network`] only).
    pub rate: Option<Rate>,
}

/// The cache directory (`~/.acm/cache`).
#[derive(Debug, Clone)]
pub struct Cache {
    dir: PathBuf,
}

pub fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `<dir>/<source>/<hash of key>.json`. `source` is one of the fixed
    /// source slugs, so it is a plain folder name.
    fn file(&self, source: &str, key: &str) -> PathBuf {
        debug_assert!(source.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
        self.dir
            .join(source)
            .join(format!("{}.json", asset_id("cache", key)))
    }

    /// The cached entry for `key`, if there is a readable one.
    pub fn load(&self, source: &str, key: &str) -> Option<Entry> {
        let f = self.file(source, key);
        let meta = std::fs::metadata(&f).ok()?;
        if !meta.is_file() || meta.len() > MAX_ENTRY_BYTES {
            return None;
        }
        let bytes = std::fs::read(&f).ok()?;
        let e: Entry = serde_json::from_slice(&bytes).ok()?;
        (e.url == key).then_some(e)
    }

    /// Writes `entry` atomically ([`crate::fsutil::write_atomic`]).
    pub fn store(&self, source: &str, entry: &Entry) -> std::io::Result<()> {
        let f = self.file(source, &entry.url);
        let dir = f.parent().expect("cache file has a parent");
        std::fs::create_dir_all(dir)?;
        let data = serde_json::to_vec(entry).map_err(std::io::Error::other)?;
        crate::fsutil::write_atomic(&f, &data)
    }

    /// `true` when `entry` was confirmed less than [`TTL`] before `now`.
    pub fn is_fresh(entry: &Entry, now: SystemTime) -> bool {
        Self::is_within(entry, now, TTL)
    }

    /// `true` when `entry` was confirmed less than `max_age` before `now`
    /// ([`FOREVER`]: whenever it was).
    pub fn is_within(entry: &Entry, now: SystemTime, max_age: Duration) -> bool {
        let now = unix(now);
        now >= entry.fetched_at && now - entry.fetched_at < max_age.as_secs()
    }

    /// GET `url` through the cache. See the module docs for the rules.
    pub async fn fetch<F: Fetch>(
        &self,
        fetcher: &F,
        source: &str,
        url: &str,
        now: SystemTime,
        force: bool,
    ) -> Result<Cached, FetchError> {
        self.fetch_within(fetcher, source, url, now, TTL, force)
            .await
    }

    /// [`Cache::fetch`], with a copy reused for `max_age` instead of
    /// [`TTL`] (the update checks: a few minutes).
    pub async fn fetch_within<F: Fetch>(
        &self,
        fetcher: &F,
        source: &str,
        url: &str,
        now: SystemTime,
        max_age: Duration,
        force: bool,
    ) -> Result<Cached, FetchError> {
        let old = self.load(source, url);
        if !force
            && let Some(e) = &old
            && Self::is_within(e, now, max_age)
        {
            return Ok(Cached {
                body: e.body.clone(),
                fetched_at: e.fetched_at,
                got: Got::Cache,
                note: None,
                error: None,
                rate: None,
            });
        }
        let mut req = FetchRequest::new(url);
        if let Some(e) = &old {
            req.etag = e.etag.clone();
            req.last_modified = e.last_modified.clone();
        }
        let (entry, rate) = match fetcher.get(req).await {
            Ok(FetchOutcome::Fresh {
                body,
                etag,
                last_modified,
                rate,
            }) => (
                Entry {
                    url: url.to_string(),
                    fetched_at: unix(now),
                    etag,
                    last_modified,
                    body: String::from_utf8_lossy(&body).into_owned(),
                },
                rate,
            ),
            Ok(FetchOutcome::NotModified { rate }) => match old {
                Some(mut e) => {
                    e.fetched_at = unix(now);
                    (e, rate)
                }
                // A 304 without a copy cannot happen (no validators sent).
                None => return Err(FetchError::Network),
            },
            Err(err) => {
                return match old {
                    Some(e) => Ok(Cached {
                        body: e.body,
                        fetched_at: e.fetched_at,
                        got: Got::Stale,
                        note: Some(err.text()),
                        error: Some(err),
                        rate: None,
                    }),
                    None => Err(err),
                };
            }
        };
        let note = self.store(source, &entry).err().map(|e| {
            log::warn!("キャッシュを保存できませんでした: {e}");
            common::cache_save_failed()
        });
        Ok(Cached {
            body: entry.body,
            fetched_at: entry.fetched_at,
            got: Got::Network,
            note,
            error: None,
            rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at: u64) -> Entry {
        Entry {
            url: "u".into(),
            fetched_at: at,
            etag: None,
            last_modified: None,
            body: String::new(),
        }
    }

    #[test]
    fn ages() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let five = Duration::from_secs(300);
        assert!(Cache::is_within(&entry(10_000 - 299), now, five));
        assert!(!Cache::is_within(&entry(10_000 - 300), now, five));
        assert!(Cache::is_within(&entry(0), now, FOREVER));
        // A copy from the future (a clock set back) is not fresh.
        assert!(!Cache::is_within(&entry(20_000), now, FOREVER));
        assert!(Cache::is_fresh(&entry(10_000 - 3_600), now));
    }
}
