//! The official MCP Registry (`registry.modelcontextprotocol.io`).
//!
//! API: `GET /v0.1/servers?limit=100&version=latest&cursor=...`; the answer is
//! `{ servers: [{ server, _meta }], metadata: { nextCursor, count } }`
//! (official OpenAPI document, checked 2026-11). The registry is a preview and
//! its versions change, so everything version-specific is in this file: the
//! URL ([`API_VERSION`]), the page walk and [`parse`]. A shape it does not
//! know fails this source only.
//!
//! The registry has more than 20,000 servers (measured: 200 pages of 100 in
//! 161 s) and sends no ETag, so only the first [`MAX_PAGES`] pages (sorted by
//! name) are fetched, and the result is kept for 24 hours as one cache entry.

use serde_json::Value;
use url::Url;

use super::cache::{Cache, Cached, Entry, Got, unix};
use super::model::{
    Limited, Link, LinkKind, MarketItem, MarketKind, McpOffer, McpPackage, McpRemote, SourceId,
};
use super::net::Fetch;
use super::text::{self, MAX_DESCRIPTION, MAX_NAME};
use super::{Acc, Ctx, about, item_id};
use crate::text::{Text, common};

pub const BASE: &str = "https://registry.modelcontextprotocol.io";
pub const API_VERSION: &str = "v0.1";
/// Servers per page (the API's maximum).
pub const PAGE_LIMIT: u32 = 100;
/// Pages fetched per refresh (measured: 80 KB per page, 5 pages in about
/// 1.8 s over one kept-alive connection).
pub const MAX_PAGES: usize = 5;

const SRC: SourceId = SourceId::McpRegistry;
const CATALOG: &str = "registry.modelcontextprotocol.io";

fn page_url(cursor: Option<&str>) -> String {
    let mut u = Url::parse(&format!("{BASE}/{API_VERSION}/servers")).expect("static URL");
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("limit", &PAGE_LIMIT.to_string());
        q.append_pair("version", "latest");
        if let Some(c) = cursor {
            q.append_pair("cursor", c);
        }
    }
    u.to_string()
}

/// Cache key of the whole walk (no single URL stands for it).
fn walk_key() -> String {
    format!("{}#pages={MAX_PAGES}", page_url(None))
}

struct Walk {
    servers: Vec<Value>,
    pages: usize,
    more: bool,
}

/// An answer the registry did not give in the shape acm knows.
fn shape() -> Text {
    crate::text!(
        "応答の形式が想定と違います(API の版が変わった可能性があります)",
        "The response is not in a form acm knows (the API version may have changed)"
    )
}

/// One page: `(servers, nextCursor)`, or why its shape is not understood.
fn split_page(body: &[u8]) -> Result<(Vec<Value>, Option<String>), Text> {
    let v: Value = serde_json::from_slice(body).map_err(|_| shape())?;
    let servers = match v.get("servers") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Null) => Vec::new(),
        _ => return Err(shape()),
    };
    let next = v
        .get("metadata")
        .and_then(|m| m.get("nextCursor"))
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    Ok((servers, next))
}

async fn walk<F: Fetch>(ctx: &Ctx<'_, F>) -> Result<Walk, (Text, Walk)> {
    let mut w = Walk {
        servers: Vec::new(),
        pages: 0,
        more: false,
    };
    let mut cursor: Option<String> = None;
    loop {
        let req = super::net::FetchRequest::new(page_url(cursor.as_deref()));
        let body = match ctx.fetcher.get(req).await {
            Ok(super::net::FetchOutcome::Fresh { body, .. }) => body,
            // No validators are sent, so a 304 is not an answer.
            Ok(super::net::FetchOutcome::NotModified { .. }) => {
                return Err((
                    crate::text!("取得できませんでした", "Could not fetch it"),
                    w,
                ));
            }
            Err(e) => return Err((e.text(), w)),
        };
        let (mut servers, next) = match split_page(&body) {
            Ok(x) => x,
            Err(m) => return Err((m, w)),
        };
        w.servers.append(&mut servers);
        w.pages += 1;
        match next {
            Some(c) if w.pages < MAX_PAGES => cursor = Some(c),
            Some(_) => {
                w.more = true;
                return Ok(w);
            }
            None => return Ok(w),
        }
    }
}

/// Cached body: `{ "pages": n, "more": bool, "servers": [...] }`.
fn pack(w: &Walk) -> String {
    serde_json::json!({ "pages": w.pages, "more": w.more, "servers": w.servers }).to_string()
}

fn unpack(body: &str) -> Option<Walk> {
    let v: Value = serde_json::from_str(body).ok()?;
    Some(Walk {
        servers: v.get("servers")?.as_array()?.clone(),
        pages: v.get("pages")?.as_u64()? as usize,
        more: v.get("more")?.as_bool()?,
    })
}

pub(super) async fn load<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    let mut acc = Acc::new(SRC);
    let key = walk_key();
    let old = ctx.cache.load(SRC.slug(), &key);
    let fresh = old
        .as_ref()
        .filter(|e| !ctx.force && Cache::is_fresh(e, ctx.now));
    let (walk, cached) = if let Some(e) = fresh {
        let Some(w) = unpack(&e.body) else {
            // The screen's button is not named (its name may change).
            acc.fail(crate::text!(
                "MCP Registry: キャッシュを読めませんでした。取得し直してください",
                "MCP Registry: Could not read the cache. Fetch it again"
            ));
            return acc;
        };
        let c = Cached {
            body: String::new(),
            fetched_at: e.fetched_at,
            got: Got::Cache,
            note: None,
            error: None,
            rate: None,
        };
        (w, c)
    } else {
        match walk(ctx).await {
            Ok(w) => {
                let entry = Entry {
                    url: key.clone(),
                    fetched_at: unix(ctx.now),
                    etag: None,
                    last_modified: None,
                    body: pack(&w),
                };
                let note = ctx.cache.store(SRC.slug(), &entry).err().map(|e| {
                    log::warn!("キャッシュを保存できませんでした: {e}");
                    common::cache_save_failed()
                });
                let c = Cached {
                    body: String::new(),
                    fetched_at: entry.fetched_at,
                    got: Got::Network,
                    note,
                    error: None,
                    rate: None,
                };
                (w, c)
            }
            Err((why, partial)) => match old.as_ref().and_then(|e| unpack(&e.body).map(|w| (w, e)))
            {
                Some((w, e)) => {
                    let c = Cached {
                        body: String::new(),
                        fetched_at: e.fetched_at,
                        got: Got::Stale,
                        note: Some(why),
                        error: None,
                        rate: None,
                    };
                    (w, c)
                }
                None if !partial.servers.is_empty() => {
                    let pages = partial.pages;
                    acc.note(if pages == 1 {
                        crate::text!(
                            "MCP Registry: 途中までしか取得できませんでした({pages} ページ)。{why}",
                            "MCP Registry: Only part of it could be fetched ({pages} page). {why}",
                            pages = pages,
                            why = why,
                        )
                    } else {
                        crate::text!(
                            "MCP Registry: 途中までしか取得できませんでした({pages} ページ)。{why}",
                            "MCP Registry: Only part of it could be fetched ({pages} pages). {why}",
                            pages = pages,
                            why = why,
                        )
                    });
                    let c = Cached {
                        body: String::new(),
                        fetched_at: unix(ctx.now),
                        got: Got::Network,
                        note: None,
                        error: None,
                        rate: None,
                    };
                    (partial, c)
                }
                None => {
                    acc.fail(about("MCP Registry", &why));
                    return acc;
                }
            },
        }
    };
    acc.cached(CATALOG, &cached);
    acc.items = parse(&walk.servers, &ctx.index);
    if walk.more {
        acc.limited = Some(Limited {
            pages: walk.pages,
            shown: acc.items.len(),
        });
    }
    acc
}

fn s<'v>(v: &'v Value, k: &str) -> Option<&'v str> {
    v.get(k).and_then(Value::as_str)
}

/// Registry entries to listings. Unknown or missing fields are skipped;
/// deleted servers are left out.
pub fn parse(servers: &[Value], index: &super::installed::Index) -> Vec<MarketItem> {
    let mut out = Vec::new();
    for entry in servers {
        let Some(server) = entry.get("server") else {
            continue;
        };
        let Some(name) = s(server, "name")
            .map(|n| text::line(n, MAX_NAME))
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        let meta = entry
            .get("_meta")
            .and_then(|m| m.get("io.modelcontextprotocol.registry/official"));
        let status = meta.and_then(|m| s(m, "status")).unwrap_or("active");
        if status == "deleted" {
            continue;
        }
        let title = text::opt_line(s(server, "title"), MAX_NAME);
        let mut offer = McpOffer::default();
        for r in server
            .get("remotes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            offer.remotes.push(McpRemote {
                transport: text::line(s(r, "type").unwrap_or("unknown"), 40),
                url: s(r, "url").and_then(text::https_url),
            });
        }
        for p in server
            .get("packages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(identifier) = text::opt_line(s(p, "identifier"), MAX_NAME) else {
                continue;
            };
            offer.packages.push(McpPackage {
                registry: text::line(s(p, "registryType").unwrap_or("unknown"), 40),
                identifier,
                version: text::opt_line(s(p, "version"), 80),
                transport: p
                    .get("transport")
                    .and_then(|t| s(t, "type"))
                    .map(|t| text::line(t, 40)),
            });
        }
        let mut links = Vec::new();
        if let Some(u) = s(server, "websiteUrl").and_then(text::https_url) {
            links.push(Link {
                kind: LinkKind::Homepage,
                url: u,
            });
        }
        if let Some(u) = server
            .get("repository")
            .and_then(|r| s(r, "url"))
            .and_then(text::https_url)
            && !links.iter().any(|l| l.url == u)
        {
            links.push(Link {
                kind: LinkKind::Repository,
                url: u,
            });
        }
        let urls: Vec<&str> = offer
            .remotes
            .iter()
            .filter_map(|r| r.url.as_deref())
            .collect();
        let short = name.rsplit('/').next().unwrap_or(&name).to_string();
        let installed = index.mcp(&urls, &[&short, title.as_deref().unwrap_or("")]);
        out.push(MarketItem {
            id: item_id(SRC, CATALOG, &name),
            source: SRC,
            kind: MarketKind::Mcp,
            title,
            description: text::line(s(server, "description").unwrap_or(""), MAX_DESCRIPTION),
            version: text::opt_line(s(server, "version"), 80),
            catalog: CATALOG.to_string(),
            marketplace_id: None,
            links,
            installed,
            category: None,
            author: None,
            updated_at: meta
                .and_then(|m| s(m, "updatedAt").or_else(|| s(m, "publishedAt")))
                .map(|t| text::line(t, 40)),
            installs: None,
            mcp: Some(offer),
            deprecated: status == "deprecated",
            has_detail: false,
            path: None,
            detail_url: None,
            name,
        });
    }
    out
}
