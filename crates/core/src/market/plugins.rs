//! Plugin listings of Claude Code, Copilot and Codex.
//!
//! Which marketplaces there are, and where each keeps its manifest, is
//! [`super::catalogs::read`] (files only). Here each manifest becomes
//! listings; a marketplace with no local copy is fetched from GitHub, and
//! its row gets what the answer says. Versions and install counts of Claude
//! Code come from `~/.claude/plugins/plugin-catalog-cache.json`; Codex's
//! descriptions from each plugin's manifest, then from the marketplace's
//! entry (Codex's own order), for all of its manifest places.
//!
//! A 404 from GitHub is kept for 24 hours too, so a marketplace that is not
//! there (or is private) is not asked for again until then or a manual
//! refresh.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::cache::{Cache, Cached, Entry, Got, unix};
use super::catalogs::{self, CatalogFetch, CatalogRead, fill_fetched, shape_why, through_link};
use super::model::{
    FetchedBasis, Link, LinkKind, MarketItem, MarketKind, MarketplaceState, SourceId,
};
use super::net::{Fetch, FetchError};
use super::text::{self, MAX_DESCRIPTION, MAX_NAME};
use super::{Acc, Ctx, about, iso, item_id, mtime_secs, previous_copy};
use crate::model::HarnessId;
use crate::text::Text;

/// Where a Codex plugin keeps its manifest, in Codex's order (its root
/// `plugin.json` counts only with a schema of its own, which acm does not
/// check, so it is not read).
const CODEX_PLUGIN_FILES: [&str; 3] = [
    ".codex-plugin/plugin.json",
    ".claude-plugin/plugin.json",
    ".cursor-plugin/plugin.json",
];

fn s<'v>(v: &'v Value, k: &str) -> Option<&'v str> {
    v.get(k).and_then(Value::as_str)
}

fn raw_url(repo: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/HEAD/{path}")
}

/// `true` for a relative path that stays inside its base folder.
pub(super) fn is_inner(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn author_of(v: &Value) -> Option<String> {
    match v.get("author") {
        Some(Value::String(a)) => text::opt_line(Some(a), MAX_NAME),
        Some(a) => text::opt_line(s(a, "name"), MAX_NAME),
        None => None,
    }
}

/// Where a marketplace's plugin lives, as a link.
fn source_link(source: Option<&Value>, market_repo: Option<&str>) -> Option<String> {
    match source? {
        Value::String(rel) => {
            let rel = rel.trim_start_matches("./").trim_end_matches('/');
            let repo = market_repo?;
            if rel.is_empty() {
                text::https_url(&format!("https://github.com/{repo}"))
            } else if is_inner(rel) {
                text::https_url(&format!("https://github.com/{repo}/tree/HEAD/{rel}"))
            } else {
                None
            }
        }
        o @ Value::Object(_) => {
            let kind = s(o, "source").unwrap_or("");
            let repo = s(o, "repo")
                .filter(|r| text::is_owner_repo(r))
                .map(str::to_string)
                .or_else(|| s(o, "url").and_then(text::github_repo_of));
            let sub = s(o, "path").filter(|p| is_inner(p.trim_start_matches("./")));
            match (kind, repo) {
                (_, Some(repo)) => {
                    let base = format!("https://github.com/{repo}");
                    let r = s(o, "ref").filter(|r| {
                        r.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
                    });
                    let url = match sub {
                        Some(p) => format!(
                            "{base}/tree/{}/{}",
                            r.unwrap_or("HEAD"),
                            p.trim_start_matches("./")
                        ),
                        None => base,
                    };
                    text::https_url(&url)
                }
                (_, None) => s(o, "url").and_then(text::https_url),
            }
        }
        _ => None,
    }
}

/// What a marketplace parse needs besides the JSON.
struct Market<'a> {
    src: SourceId,
    harness: HarnessId,
    /// The name installs are recorded under (`name@<alias>`).
    alias: &'a str,
    /// GitHub repository of the marketplace (for relative plugin sources).
    repo: Option<&'a str>,
    /// Its row.
    row: &'a str,
}

/// `marketplace.json` (Claude Code / Copilot format) to listings.
fn parse_marketplace<F: Fetch>(
    ctx: &Ctx<'_, F>,
    v: &Value,
    m: &Market<'_>,
    catalog: Option<&Value>,
) -> Option<Vec<MarketItem>> {
    let plugins = v.get("plugins")?.as_array()?;
    let mut out = Vec::new();
    for p in plugins {
        let Some(name) = text::opt_line(s(p, "name"), MAX_NAME) else {
            continue;
        };
        let cat = catalog.and_then(|c| c.get(format!("{name}@{}", m.alias)));
        let mut links = Vec::new();
        if let Some(u) = s(p, "homepage").and_then(text::https_url) {
            links.push(Link {
                kind: LinkKind::Homepage,
                url: u,
            });
        }
        let repo = s(p, "repository")
            .and_then(text::https_url)
            .or_else(|| source_link(p.get("source"), m.repo));
        if let Some(u) = repo
            && !links.iter().any(|l| l.url == u)
        {
            links.push(Link {
                kind: LinkKind::Repository,
                url: u,
            });
        }
        let version = text::opt_line(s(p, "version"), 80)
            .or_else(|| cat.and_then(|c| text::opt_line(s(c, "version"), 80)));
        out.push(MarketItem {
            id: item_id(m.src, m.alias, &name),
            source: m.src,
            kind: MarketKind::Plugin,
            title: text::opt_line(s(p, "displayName"), MAX_NAME),
            description: text::line(s(p, "description").unwrap_or(""), MAX_DESCRIPTION),
            version,
            catalog: text::line(m.alias, MAX_NAME),
            marketplace_id: Some(m.row.to_string()),
            links,
            installed: ctx.index.plugin(m.harness, &name, m.alias),
            category: text::opt_line(s(p, "category"), 80),
            author: author_of(p),
            updated_at: cat.and_then(|c| text::opt_line(s(c, "last_updated"), 40)),
            installs: cat
                .and_then(|c| c.get("unique_installs"))
                .and_then(Value::as_u64),
            mcp: None,
            deprecated: false,
            has_detail: false,
            path: None,
            detail_url: None,
            name,
        });
    }
    Some(out)
}

/// The key under which a 404 of `url` is kept.
fn not_found_key(url: &str) -> String {
    format!("404 {url}")
}

/// One URL through the cache, with its 404 kept for [`super::cache::TTL`]
/// (a manual refresh asks again). A previous copy older than the 404 is
/// shown without asking.
async fn fetch_or_known_missing<F: Fetch>(
    ctx: &Ctx<'_, F>,
    src: SourceId,
    url: &str,
) -> Result<Cached, FetchError> {
    let key = not_found_key(url);
    let missing = ctx
        .cache
        .load(src.slug(), &key)
        .filter(|m| !ctx.force && Cache::is_fresh(m, ctx.now));
    if let Some(m) = missing {
        match ctx.cache.load(src.slug(), url) {
            None => return Err(FetchError::NotFound),
            Some(copy) if copy.fetched_at < m.fetched_at => {
                return Ok(Cached {
                    body: copy.body,
                    fetched_at: copy.fetched_at,
                    got: Got::Stale,
                    note: Some(FetchError::NotFound.text()),
                    error: Some(FetchError::NotFound),
                    rate: None,
                });
            }
            // Fetched since then.
            Some(_) => {}
        }
    }
    let answer = ctx.fetch(src, url).await;
    let not_found = match &answer {
        Ok(c) => c.error == Some(FetchError::NotFound),
        Err(e) => *e == FetchError::NotFound,
    };
    if not_found {
        let entry = Entry {
            url: key,
            fetched_at: unix(ctx.now),
            etag: None,
            last_modified: None,
            body: String::new(),
        };
        if let Err(e) = ctx.cache.store(src.slug(), &entry) {
            log::warn!("キャッシュを保存できませんでした: {e}");
        }
    }
    answer
}

/// Fetches `<repo>/<path>` for the first path that exists.
async fn fetch_first<F: Fetch>(
    ctx: &Ctx<'_, F>,
    src: SourceId,
    fetch: &CatalogFetch,
) -> Result<Cached, FetchError> {
    let mut last = FetchError::NotFound;
    for p in &fetch.candidates {
        match fetch_or_known_missing(ctx, src, &raw_url(&fetch.repo, p)).await {
            Ok(c) => return Ok(c),
            Err(FetchError::NotFound) => last = FetchError::NotFound,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

// ---- Codex --------------------------------------------------------------------

/// The folder of a Codex plugin inside its marketplace, from the entry's
/// `source`: a path starting with `./` (a `.cursor-plugin` marketplace may
/// leave it out), as a string or as `{"source": "local", "path"}`. `None`
/// for a plugin from elsewhere, or a path that leaves the marketplace.
fn codex_plugin_dir(source: Option<&Value>, cursor: bool) -> Option<PathBuf> {
    let rel = match source? {
        Value::String(raw) => match raw.as_str() {
            "." | "./" => return Some(PathBuf::new()),
            raw => match raw.strip_prefix("./") {
                Some(rest) => rest,
                None if cursor => raw,
                None => return None,
            },
        },
        o @ Value::Object(_) if matches!(s(o, "source"), None | Some("local")) => {
            s(o, "path")?.trim_start_matches("./")
        }
        _ => return None,
    };
    is_inner(rel).then(|| PathBuf::from(rel))
}

/// The first manifest of the plugin folder `dir`; `copy` is the copy it
/// must be in without a link.
fn codex_plugin_manifest<F: Fetch>(
    ctx: &Ctx<'_, F>,
    dir: &Path,
    copy: Option<&Path>,
) -> Option<Value> {
    for rel in CODEX_PLUGIN_FILES {
        let f = dir.join(rel);
        if copy.is_some_and(|c| through_link(c, &f)) {
            return None;
        }
        match ctx.local_json(&f) {
            Ok(Some(v)) => return Some(v),
            Ok(None) => {}
            Err(_) => return None,
        }
    }
    None
}

/// A Codex marketplace's manifest to listings: each field from the plugin's
/// manifest, else from the entry.
fn parse_codex<F: Fetch>(
    ctx: &Ctx<'_, F>,
    v: &Value,
    m: &Market<'_>,
    local: &Local<'_>,
) -> Option<Vec<MarketItem>> {
    let plugins = v.get("plugins")?.as_array()?;
    let cursor = local
        .file
        .parent()
        .is_some_and(|p| p.ends_with(".cursor-plugin"));
    let mut out = Vec::new();
    for p in plugins {
        let Some(name) = text::opt_line(s(p, "name"), MAX_NAME) else {
            continue;
        };
        let manifest = codex_plugin_dir(p.get("source"), cursor)
            .zip(local.root)
            .and_then(|(rel, root)| codex_plugin_manifest(ctx, &root.join(rel), local.copy));
        let mf = manifest.as_ref();
        let iface = mf.and_then(|x| x.get("interface"));
        let either = |key: &str| mf.and_then(|x| s(x, key)).or_else(|| s(p, key));
        let description = iface
            .and_then(|i| s(i, "shortDescription"))
            .or_else(|| either("description"))
            .unwrap_or("");
        let mut links = Vec::new();
        for (kind, url) in [
            (LinkKind::Homepage, either("homepage")),
            (LinkKind::Repository, either("repository")),
        ] {
            if let Some(u) = url.and_then(text::https_url)
                && !links.iter().any(|l: &Link| l.url == u)
            {
                links.push(Link { kind, url: u });
            }
        }
        out.push(MarketItem {
            id: item_id(m.src, m.alias, &name),
            source: m.src,
            kind: MarketKind::Plugin,
            title: iface
                .and_then(|i| text::opt_line(s(i, "displayName"), MAX_NAME))
                .or_else(|| text::opt_line(s(p, "displayName"), MAX_NAME)),
            description: text::line(description, MAX_DESCRIPTION),
            version: text::opt_line(either("version"), 80),
            catalog: text::line(m.alias, MAX_NAME),
            marketplace_id: Some(m.row.to_string()),
            links,
            installed: ctx.index.plugin(m.harness, &name, m.alias),
            category: text::opt_line(s(p, "category"), 80)
                .or_else(|| iface.and_then(|i| text::opt_line(s(i, "category"), 80))),
            author: mf.and_then(author_of).or_else(|| author_of(p)),
            updated_at: None,
            installs: None,
            mcp: None,
            deprecated: false,
            has_detail: false,
            path: None,
            detail_url: None,
            name,
        });
    }
    Some(out)
}

// ---- the listing ----------------------------------------------------------------

/// A manifest on this PC.
struct Local<'a> {
    file: &'a Path,
    /// The marketplace's folder.
    root: Option<&'a Path>,
    /// The copy the harness keeps, when it is in one.
    copy: Option<&'a Path>,
}

/// Why acm's fetch (without sign-in) says the marketplace is not open to it.
fn refused(e: Option<&FetchError>) -> bool {
    matches!(e, Some(FetchError::NotFound | FetchError::Status(403)))
}

fn inaccessible(harness: HarnessId) -> Text {
    match harness {
        HarnessId::Copilot => crate::text!(
            "acm からは取得できませんでした。非公開か、存在しない可能性があります。Copilot はサインインしていれば取得できることがあります",
            "acm could not fetch it. It may be private or may not exist. Copilot may be able to fetch it if you are signed in"
        ),
        _ => crate::text!(
            "acm からは取得できませんでした。非公開か、存在しない可能性があります",
            "acm could not fetch it. It may be private or may not exist"
        ),
    }
}

/// Lists one marketplace: its row, and its listings from the local manifest
/// or from GitHub.
async fn list_one<F: Fetch>(
    ctx: &Ctx<'_, F>,
    acc: &mut Acc,
    src: SourceId,
    harness: HarnessId,
    read: CatalogRead,
    catalog: Option<&Value>,
) {
    let CatalogRead {
        row,
        manifest,
        fetch,
        says,
        repo,
        copy,
    } = read;
    let (name, key, id) = (row.name.clone(), row.facts.key.clone(), row.id.clone());
    let root = row.facts.root.clone();
    let at = acc.markets.len();
    acc.markets.push(row);
    for say in says {
        acc.row_say(&name, say);
    }
    let market = Market {
        src,
        harness,
        alias: &key,
        repo: repo.as_deref(),
        row: &id,
    };
    if let Some((v, file)) = manifest {
        let items = match harness {
            HarnessId::Codex => {
                let local = Local {
                    file: &file,
                    root: root.as_deref(),
                    copy: copy.as_deref(),
                };
                parse_codex(ctx, &v, &market, &local)
            }
            _ => parse_marketplace(ctx, &v, &market, catalog),
        };
        if let Some(mut items) = items {
            acc.disk(&name, mtime_secs(&file));
            acc.items.append(&mut items);
        }
        return;
    }
    let Some(fetch) = fetch else { return };
    match fetch_first(ctx, src, &fetch).await {
        Ok(c) => {
            let items = serde_json::from_str::<Value>(&c.body).ok().and_then(|v| {
                fill_fetched(&mut acc.markets[at], &v)
                    .then(|| parse_marketplace(ctx, &v, &market, catalog))
                    .flatten()
            });
            let Some(mut items) = items else {
                acc.markets[at].state = MarketplaceState::Invalid;
                acc.row_fail(&name, shape_why());
                return;
            };
            acc.cached(&name, &c);
            acc.items.append(&mut items);
            let row = &mut acc.markets[at];
            row.fetched_at = iso(c.fetched_at);
            row.fetched_basis = Some(match c.got {
                Got::Network => FetchedBasis::Network,
                Got::Cache | Got::Stale => FetchedBasis::Cache,
            });
            if c.got == Got::Stale {
                row.state = if refused(c.error.as_ref()) {
                    row.messages.push(inaccessible(harness));
                    MarketplaceState::Inaccessible
                } else {
                    MarketplaceState::Stale
                };
                row.messages.push(previous_copy(c.note.as_ref()));
            } else if let Some(note) = c.note {
                row.messages.push(note);
            }
        }
        Err(e) => {
            acc.fail(about(&name, &e));
            let row = &mut acc.markets[at];
            if refused(Some(&e)) {
                row.state = MarketplaceState::Inaccessible;
                row.messages.push(inaccessible(harness));
            } else {
                row.state = MarketplaceState::NotFetched;
                row.messages.push(e.text());
            }
        }
    }
}

/// Every marketplace of `harness` ([`catalogs::read`]), listed.
async fn list<F: Fetch>(
    ctx: &Ctx<'_, F>,
    src: SourceId,
    harness: HarnessId,
    catalog: Option<&Value>,
) -> Acc {
    let mut acc = Acc::new(src);
    let found = catalogs::read(ctx.paths, &ctx.fs, harness);
    for m in found.failures {
        acc.fail(m);
    }
    for m in found.notes {
        acc.note(m);
    }
    for read in found.rows {
        list_one(ctx, &mut acc, src, harness, read, catalog).await;
    }
    acc
}

pub(super) async fn claude<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    // The catalog is optional: without it there are no install counts.
    let catalog = ctx
        .local_json(&ctx.paths.claude_plugin_catalog())
        .ok()
        .flatten();
    let plugins = catalog
        .as_ref()
        .and_then(|c| c.get("catalog"))
        .and_then(|c| c.get("plugins"));
    list(ctx, SourceId::ClaudePlugins, HarnessId::Claude, plugins).await
}

pub(super) async fn copilot<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    list(ctx, SourceId::CopilotPlugins, HarnessId::Copilot, None).await
}

pub(super) async fn codex<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    list(ctx, SourceId::CodexPlugins, HarnessId::Codex, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_plugin_folders() {
        let dir = |v: Value| codex_plugin_dir(Some(&v), false);
        assert_eq!(dir(json!("./plugins/x")), Some(PathBuf::from("plugins/x")));
        assert_eq!(dir(json!("./")), Some(PathBuf::new()));
        assert_eq!(dir(json!("plugins/x")), None);
        assert_eq!(
            codex_plugin_dir(Some(&json!("plugins/x")), true),
            Some(PathBuf::from("plugins/x"))
        );
        assert_eq!(dir(json!("./../out")), None);
        assert_eq!(
            dir(json!({"source": "local", "path": "./p"})),
            Some(PathBuf::from("p"))
        );
        assert_eq!(dir(json!({"path": "p"})), Some(PathBuf::from("p")));
        assert_eq!(dir(json!({"source": "local", "path": "../p"})), None);
        assert_eq!(
            dir(json!({"source": "git-subdir", "url": "https://x/y", "path": "p"})),
            None
        );
        // A `..` anywhere leaves the marketplace.
        assert_eq!(dir(json!("./a/../b")), None);
        assert!(!is_inner(
            Component::ParentDir.as_os_str().to_str().unwrap()
        ));
    }

    #[test]
    fn source_links() {
        assert_eq!(
            source_link(Some(&json!("./plugins/x")), Some("o/m")).as_deref(),
            Some("https://github.com/o/m/tree/HEAD/plugins/x")
        );
        assert_eq!(source_link(Some(&json!("../../etc")), Some("o/m")), None);
        assert_eq!(source_link(Some(&json!("./plugins/x")), None), None);
        assert_eq!(
            source_link(Some(&json!({"source": "github", "repo": "a/b"})), None).as_deref(),
            Some("https://github.com/a/b")
        );
        assert_eq!(
            source_link(
                Some(&json!({"source": "git-subdir", "url": "https://github.com/a/b.git", "path": "p/q", "ref": "v1"})),
                None
            )
            .as_deref(),
            Some("https://github.com/a/b/tree/v1/p/q")
        );
        assert_eq!(
            source_link(
                Some(&json!({"source": "url", "url": "javascript:alert(1)"})),
                None
            ),
            None
        );
    }
}
