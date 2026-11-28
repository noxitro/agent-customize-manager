//! Plugin marketplaces of Claude Code, Copilot and Codex.
//!
//! - Claude Code: `~/.claude/plugins/known_marketplaces.json` lists the
//!   registered marketplaces and where their copy is (`installLocation`); the
//!   copy holds `.claude-plugin/marketplace.json`. Versions and install counts
//!   come from `~/.claude/plugins/plugin-catalog-cache.json`. Only a
//!   marketplace without a copy on disk is fetched from GitHub.
//! - Copilot: copies of the registered marketplaces live in Copilot's platform
//!   cache (`%LOCALAPPDATA%/copilot/marketplaces/<key>/.github/plugin/marketplace.json`,
//!   also under `_pinned/<key>/`).
//!   The list of registered marketplaces itself is in `~/.copilot/config.json`,
//!   which acm never reads, so every copy found is shown (one per name, the
//!   newest), plus the default `awesome-copilot` and the
//!   `extraKnownMarketplaces` of `~/.copilot/settings.json`, fetched from GitHub
//!   only when there is no copy. No Copilot command is run.
//! - Codex: `[marketplaces.<name>]` of `config.toml` with `source_type =
//!   "local"`; the folder holds `.agents/plugins/marketplace.json` and every
//!   plugin's `.codex-plugin/plugin.json`. Codex needs no network here.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::model::{Link, LinkKind, MarketItem, MarketKind, SourceId};
use super::net::{Fetch, FetchError};
use super::text::{self, MAX_DESCRIPTION, MAX_NAME};
use super::{Acc, Ctx, about, item_id, mtime_secs};
use crate::model::HarnessId;
use crate::text::{Text, common};

/// Copilot's default marketplace.
pub const COPILOT_DEFAULT: (&str, &str) = ("awesome-copilot", "github/awesome-copilot");

fn s<'v>(v: &'v Value, k: &str) -> Option<&'v str> {
    v.get(k).and_then(Value::as_str)
}

fn raw_url(repo: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/HEAD/{path}")
}

/// `true` for a location on the network or in the device namespace:
/// `\\server\share`, `//server/share`, `\\?\UNC\...`, `\\.\...`. acm does not
/// open these (a disconnected share can stall the listing, a device path can
/// be a pipe). `\\?\C:\...` (a verbatim local drive, as Codex writes it) is
/// local.
pub(crate) fn is_network_path(path: &str) -> bool {
    let p = path.trim().replace('/', "\\");
    if let Some(rest) = p.strip_prefix("\\\\?\\") {
        let b = rest.as_bytes();
        return !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\');
    }
    p.starts_with("\\\\")
}

fn network_note(shown: &str) -> Text {
    crate::text!(
        "{shown}: ネットワーク上の場所にあるため読みません(切断中に待たされるおそれがあるため)",
        "{shown}: acm does not read it, as it is on a network location (acm could hang while the location is disconnected)",
        shown = shown,
    )
}

/// `true` for a relative path that stays inside its base folder.
fn is_inner(rel: &str) -> bool {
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

fn shape_error(where_: &str) -> Text {
    crate::text!(
        "{where_}: marketplace.json の形式が想定と違います",
        "{where_}: marketplace.json is not in a form acm knows",
        where_ = where_,
    )
}

/// Fetches `<repo>/<path>` for the first path that exists.
async fn fetch_first<F: Fetch>(
    ctx: &Ctx<'_, F>,
    src: SourceId,
    repo: &str,
    paths: &[&str],
) -> Result<super::cache::Cached, FetchError> {
    let mut last = FetchError::NotFound;
    for p in paths {
        match ctx.fetch(src, &raw_url(repo, p)).await {
            Ok(c) => return Ok(c),
            Err(FetchError::NotFound) => last = FetchError::NotFound,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

// ---- Claude Code --------------------------------------------------------------

pub(super) async fn claude<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    const SRC: SourceId = SourceId::ClaudePlugins;
    let mut acc = Acc::new(SRC);
    let known = match ctx.local_json(&ctx.paths.claude_known_marketplaces()) {
        Ok(Some(v)) => v,
        Ok(None) => {
            acc.note(crate::text!(
                "Claude Code に登録された marketplace はありません",
                "No marketplace is registered in Claude Code"
            ));
            return acc;
        }
        Err(m) => {
            acc.fail(m);
            return acc;
        }
    };
    let Some(known) = known.as_object() else {
        acc.fail(shape_error("known_marketplaces.json"));
        return acc;
    };
    // The catalog is optional: without it there are no install counts.
    let catalog = ctx
        .local_json(&ctx.paths.claude_plugin_catalog())
        .ok()
        .flatten();
    let catalog_plugins = catalog
        .as_ref()
        .and_then(|c| c.get("catalog"))
        .and_then(|c| c.get("plugins"));
    for (alias, e) in known {
        let alias_shown = text::line(alias, MAX_NAME);
        let src = e.get("source");
        let repo = src.and_then(|s| {
            s.get("repo")
                .and_then(Value::as_str)
                .filter(|r| text::is_owner_repo(r))
                .map(str::to_string)
                .or_else(|| {
                    s.get("url")
                        .and_then(Value::as_str)
                        .and_then(text::github_repo_of)
                })
        });
        if s(e, "installLocation").is_some_and(is_network_path) {
            acc.fail(network_note(&alias_shown));
            continue;
        }
        let file = s(e, "installLocation")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(".claude-plugin").join("marketplace.json"));
        let mut local_err = None;
        if let Some(f) = &file {
            match ctx.local_json(f) {
                Ok(Some(v)) => {
                    let m = Market {
                        src: SRC,
                        harness: HarnessId::Claude,
                        alias,
                        repo: repo.as_deref(),
                    };
                    match parse_marketplace(ctx, &v, &m, catalog_plugins) {
                        Some(mut items) => {
                            acc.disk(&alias_shown, mtime_secs(f));
                            acc.items.append(&mut items);
                        }
                        None => acc.fail(shape_error(&alias_shown)),
                    }
                    continue;
                }
                Ok(None) => {}
                Err(m) => local_err = Some(m),
            }
        }
        // No copy on disk: the marketplace's repository on GitHub.
        let Some(repo) = repo else {
            acc.fail(local_err.unwrap_or_else(|| {
                crate::text!(
                    "{alias}: 手元に写しが無く、GitHub の場所も分かりません",
                    "{alias}: There is no copy on this PC, and its repository on GitHub is not known",
                    alias = alias_shown,
                )
            }));
            continue;
        };
        match fetch_first(ctx, SRC, &repo, &[".claude-plugin/marketplace.json"]).await {
            Ok(c) => match serde_json::from_str::<Value>(&c.body).ok().and_then(|v| {
                let m = Market {
                    src: SRC,
                    harness: HarnessId::Claude,
                    alias,
                    repo: Some(&repo),
                };
                parse_marketplace(ctx, &v, &m, catalog_plugins)
            }) {
                Some(mut items) => {
                    acc.cached(&alias_shown, &c);
                    acc.items.append(&mut items);
                }
                None => acc.fail(shape_error(&alias_shown)),
            },
            Err(e) => acc.fail(about(&alias_shown, &e)),
        }
    }
    acc
}

// ---- Copilot --------------------------------------------------------------------

/// A marketplace Copilot knows about besides its cached copies.
enum Registered {
    Github(String),
    Dir(PathBuf),
}

const COPILOT_FILES: [&str; 2] = [
    ".github/plugin/marketplace.json",
    ".claude-plugin/marketplace.json",
];

pub(super) async fn copilot<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    const SRC: SourceId = SourceId::CopilotPlugins;
    let mut acc = Acc::new(SRC);

    // Registered marketplaces that acm can see: the default and settings.json.
    let mut registered: Vec<(String, Registered)> = vec![(
        COPILOT_DEFAULT.0.to_string(),
        Registered::Github(COPILOT_DEFAULT.1.to_string()),
    )];
    match ctx.local_json(&ctx.paths.copilot_settings()) {
        Ok(Some(v)) => {
            for (alias, e) in v
                .get("extraKnownMarketplaces")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                let Some(src) = e.get("source") else { continue };
                let reg = match s(src, "source") {
                    Some("github") => s(src, "repo")
                        .filter(|r| text::is_owner_repo(r))
                        .map(|r| Registered::Github(r.to_string())),
                    Some("git") | Some("url") => s(src, "url")
                        .and_then(text::github_repo_of)
                        .map(Registered::Github),
                    Some("directory") | Some("local")
                        if s(src, "path").is_some_and(is_network_path) =>
                    {
                        acc.fail(network_note(&text::line(alias, MAX_NAME)));
                        continue;
                    }
                    Some("directory") | Some("local") => s(src, "path")
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                        .map(Registered::Dir),
                    _ => None,
                };
                match reg {
                    Some(r) => registered.push((alias.clone(), r)),
                    None => acc.note(crate::text!(
                        "{alias}: この種類の marketplace は読めません",
                        "{alias}: acm cannot read this kind of marketplace",
                        alias = text::line(alias, MAX_NAME),
                    )),
                }
            }
        }
        Ok(None) => {}
        Err(m) => acc.note(m),
    }
    let repo_of: HashMap<String, String> = registered
        .iter()
        .filter_map(|(a, r)| match r {
            Registered::Github(repo) => Some((a.to_lowercase(), repo.clone())),
            Registered::Dir(_) => None,
        })
        .collect();

    // Copies in Copilot's cache, one per marketplace name (the newest).
    let mut copies: HashMap<String, (String, Value, PathBuf, Option<u64>)> = HashMap::new();
    let root = ctx.paths.copilot_marketplaces();
    let subdirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default()
    };
    // `_pinned/<key>/` holds copies too (measured: newer than the plain one).
    let mut dirs = Vec::new();
    for d in subdirs(&root) {
        let n = d
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if n == "_pinned" {
            dirs.extend(subdirs(&d));
        } else if !n.starts_with('_') && !n.starts_with('.') {
            dirs.push(d);
        }
    }
    dirs.sort();
    for dir in dirs {
        for rel in COPILOT_FILES {
            let f = dir.join(rel);
            match ctx.local_json(&f) {
                Ok(Some(v)) => {
                    let dir_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let name = s(&v, "name").map(str::to_string).unwrap_or(dir_name);
                    let at = mtime_secs(&f);
                    let newer = copies
                        .get(&name.to_lowercase())
                        .is_none_or(|(_, _, _, t)| at > *t);
                    if newer {
                        copies.insert(name.to_lowercase(), (name, v, f, at));
                    }
                    break;
                }
                Ok(None) => {}
                Err(m) => {
                    acc.note(m);
                    break;
                }
            }
        }
    }

    let mut names: Vec<String> = copies.keys().cloned().collect();
    names.sort();
    for key in names {
        let (alias, v, f, at) = &copies[&key];
        let m = Market {
            src: SRC,
            harness: HarnessId::Copilot,
            alias,
            repo: repo_of.get(&key).map(String::as_str),
        };
        match parse_marketplace(ctx, v, &m, None) {
            Some(mut items) => {
                acc.disk(&text::line(alias, MAX_NAME), *at);
                acc.items.append(&mut items);
            }
            None => acc.fail(shape_error(&ctx.display.path(f))),
        }
    }

    // Registered marketplaces without a copy.
    for (alias, reg) in &registered {
        if copies.contains_key(&alias.to_lowercase()) {
            continue;
        }
        let shown = text::line(alias, MAX_NAME);
        let (v, got) = match reg {
            Registered::Dir(dir) => {
                let mut found = None;
                for rel in COPILOT_FILES {
                    let f = dir.join(rel);
                    match ctx.local_json(&f) {
                        Ok(Some(v)) => {
                            found = Some((v, mtime_secs(&f)));
                            break;
                        }
                        Ok(None) => {}
                        Err(m) => {
                            acc.note(m);
                            break;
                        }
                    }
                }
                let Some((v, at)) = found else {
                    acc.fail(common::marketplace_json_missing(&shown));
                    continue;
                };
                (v, Err(at))
            }
            Registered::Github(repo) => match fetch_first(ctx, SRC, repo, &COPILOT_FILES).await {
                Ok(c) => match serde_json::from_str::<Value>(&c.body) {
                    Ok(v) => (v, Ok(c)),
                    Err(_) => {
                        acc.fail(shape_error(&shown));
                        continue;
                    }
                },
                Err(e) => {
                    acc.fail(about(&shown, &e));
                    continue;
                }
            },
        };
        let repo = match reg {
            Registered::Github(r) => Some(r.as_str()),
            Registered::Dir(_) => None,
        };
        let m = Market {
            src: SRC,
            harness: HarnessId::Copilot,
            alias,
            repo,
        };
        match parse_marketplace(ctx, &v, &m, None) {
            Some(mut items) => {
                match &got {
                    Ok(c) => acc.cached(&shown, c),
                    Err(at) => acc.disk(&shown, *at),
                }
                acc.items.append(&mut items);
            }
            None => acc.fail(shape_error(&shown)),
        }
    }
    acc
}

// ---- Codex ----------------------------------------------------------------------

pub(super) async fn codex<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    const SRC: SourceId = SourceId::CodexPlugins;
    let mut acc = Acc::new(SRC);
    let path = ctx.paths.codex_config();
    let cfg = match ctx.fs.read_all(&path, 16 * 1024 * 1024) {
        Ok(b) => match std::str::from_utf8(&b)
            .ok()
            .and_then(|t| toml::from_str::<toml::Table>(t).ok())
        {
            Some(t) => t,
            None => {
                acc.fail(common::invalid_toml(&ctx.display.path(&path)));
                return acc;
            }
        },
        Err(crate::safefs::ReadError::NotFound) => {
            acc.note(crate::text!(
                "Codex の設定(config.toml)が見つかりません",
                "The Codex settings (config.toml) were not found"
            ));
            return acc;
        }
        Err(_) => {
            acc.fail(common::read_failed(&ctx.display.path(&path)));
            return acc;
        }
    };
    let Some(markets) = cfg.get("marketplaces").and_then(toml::Value::as_table) else {
        acc.note(crate::text!(
            "Codex に登録された marketplace はありません",
            "No marketplace is registered in Codex"
        ));
        return acc;
    };
    for (alias, m) in markets {
        let shown = text::line(alias, MAX_NAME);
        let ty = m
            .get("source_type")
            .and_then(toml::Value::as_str)
            .unwrap_or("");
        if ty != "local" {
            acc.note(crate::text!(
                "{shown}: 種類「{ty}」の marketplace は読めません(手元のフォルダーのものだけ対応)",
                "{shown}: acm cannot read a marketplace of type “{ty}” (only folders on this PC are supported)",
                shown = shown,
                ty = text::line(ty, 40),
            ));
            continue;
        }
        let source = m.get("source").and_then(toml::Value::as_str);
        if source.is_some_and(is_network_path) {
            acc.fail(network_note(&shown));
            continue;
        }
        let Some(root) = source.map(PathBuf::from).filter(|p| p.is_absolute()) else {
            acc.fail(crate::text!(
                "{shown}: 場所(source)がありません",
                "{shown}: It has no location (source)",
                shown = shown,
            ));
            continue;
        };
        let file = root
            .join(".agents")
            .join("plugins")
            .join("marketplace.json");
        let v = match ctx.local_json(&file) {
            Ok(Some(v)) => v,
            Ok(None) => {
                acc.fail(common::marketplace_json_missing(&shown));
                continue;
            }
            Err(e) => {
                acc.fail(e);
                continue;
            }
        };
        let Some(plugins) = v.get("plugins").and_then(Value::as_array) else {
            acc.fail(shape_error(&shown));
            continue;
        };
        acc.disk(&shown, mtime_secs(&file));
        for p in plugins {
            let Some(name) = text::opt_line(s(p, "name"), MAX_NAME) else {
                continue;
            };
            let rel = p
                .get("source")
                .and_then(|src| s(src, "path"))
                .map(|r| r.trim_start_matches("./"))
                .filter(|r| is_inner(r));
            let manifest = rel
                .map(|r| root.join(r).join(".codex-plugin").join("plugin.json"))
                .and_then(|f| ctx.local_json(&f).ok().flatten());
            let mf = manifest.as_ref();
            let iface = mf.and_then(|x| x.get("interface"));
            let description = iface
                .and_then(|i| s(i, "shortDescription"))
                .or_else(|| mf.and_then(|x| s(x, "description")))
                .unwrap_or("");
            let mut links = Vec::new();
            for (kind, url) in [
                (LinkKind::Homepage, mf.and_then(|x| s(x, "homepage"))),
                (LinkKind::Repository, mf.and_then(|x| s(x, "repository"))),
            ] {
                if let Some(u) = url.and_then(text::https_url)
                    && !links.iter().any(|l: &Link| l.url == u)
                {
                    links.push(Link { kind, url: u });
                }
            }
            acc.items.push(MarketItem {
                id: item_id(SRC, alias, &name),
                source: SRC,
                kind: MarketKind::Plugin,
                title: iface.and_then(|i| text::opt_line(s(i, "displayName"), MAX_NAME)),
                description: text::line(description, MAX_DESCRIPTION),
                version: mf.and_then(|x| text::opt_line(s(x, "version"), 80)),
                catalog: shown.clone(),
                links,
                installed: ctx.index.plugin(HarnessId::Codex, &name, alias),
                category: text::opt_line(s(p, "category"), 80)
                    .or_else(|| iface.and_then(|i| text::opt_line(s(i, "category"), 80))),
                author: mf.and_then(author_of),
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
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn network_paths_are_recognised() {
        for p in [
            r"\\server\share\mk",
            "//server/share/mk",
            r"\\?\UNC\server\share\mk",
            r"\\.\pipe\x",
            r"\\.\C:\x",
            r"\\?\GLOBALROOT\Device\x",
        ] {
            assert!(is_network_path(p), "{p}");
        }
        for p in [r"C:\data\.codex\m", r"\\?\C:\data\m", "/srv/data/m", "C:/x"] {
            assert!(!is_network_path(p), "{p}");
        }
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
