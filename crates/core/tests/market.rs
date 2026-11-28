//! Marketplace sources against a fake home and a scripted network (no real
//! network is used).

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use acm_core::market::model::{
    Installed, MarketItem, MarketResponse, Origin, SourceId, SourceState, SourceStatus,
};
use acm_core::market::net::{Fetch, FetchError, FetchOutcome, FetchRequest};
use acm_core::market::{self};
use acm_core::paths::Paths;
use acm_core::scan;
use serde_json::json;

// ---- scripted network ---------------------------------------------------------

type Answer = Result<FetchOutcome, FetchError>;

/// Answers by exact URL; the last answer of a URL repeats. Unknown URLs fail
/// with `NotFound`. Every request is logged.
#[derive(Default)]
struct Mock {
    routes: Mutex<HashMap<String, Vec<Answer>>>,
    log: Mutex<Vec<FetchRequest>>,
}

impl Mock {
    fn on(&self, url: &str, a: Answer) -> &Self {
        self.routes
            .lock()
            .unwrap()
            .entry(url.to_string())
            .or_default()
            .push(a);
        self
    }

    /// Replaces every answer of `url`.
    fn set(&self, url: &str, a: Answer) -> &Self {
        self.routes.lock().unwrap().insert(url.to_string(), vec![a]);
        self
    }

    fn take_log(&self) -> Vec<FetchRequest> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

impl Fetch for Mock {
    fn get(&self, req: FetchRequest) -> impl Future<Output = Answer> + Send {
        let answer = {
            let mut routes = self.routes.lock().unwrap();
            match routes.get_mut(&req.url) {
                Some(list) if list.len() > 1 => list.remove(0),
                Some(list) => list[0].clone(),
                None => Err(FetchError::NotFound),
            }
        };
        self.log.lock().unwrap().push(req);
        async move { answer }
    }
}

fn ok(body: &str, etag: Option<&str>) -> Answer {
    Ok(FetchOutcome::Fresh {
        body: body.as_bytes().to_vec(),
        etag: etag.map(str::to_string),
        last_modified: None,
        rate: None,
    })
}

// ---- URLs the adapters use (pinned on purpose) ------------------------------------

const REG_P1: &str =
    "https://registry.modelcontextprotocol.io/v0.1/servers?limit=100&version=latest";

fn reg_page(cursor: &str) -> String {
    format!("{REG_P1}&cursor={cursor}")
}

const TREE_ANTHROPIC: &str =
    "https://api.github.com/repos/anthropics/skills/git/trees/HEAD?recursive=1";
const TREE_VERCEL: &str =
    "https://api.github.com/repos/vercel-labs/agent-skills/git/trees/HEAD?recursive=1";
const RAW_PDF: &str =
    "https://raw.githubusercontent.com/anthropics/skills/HEAD/skills/pdf/SKILL.md";
const RAW_REMOTE_MARKET: &str =
    "https://raw.githubusercontent.com/fake-owner/fake-market/HEAD/.claude-plugin/marketplace.json";

// ---- fake home ------------------------------------------------------------------

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

struct Home {
    _tmp: tempfile::TempDir,
    home: std::path::PathBuf,
    paths: Paths,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path().join("home");
    let p = |rel: &str| h.join(rel);

    // Claude Code: one marketplace on disk, one only on GitHub.
    let mk = p(".claude/plugins/marketplaces/mk");
    write(
        &p(".claude/plugins/known_marketplaces.json"),
        &json!({
            "mk": {"source": {"source": "github", "repo": "fake-owner/mk"},
                   "installLocation": slash(&mk), "lastUpdated": "2026-01-01T00:00:00Z"},
            "remote-mk": {"source": {"source": "github", "repo": "fake-owner/fake-market"},
                          "installLocation": slash(&p(".claude/plugins/marketplaces/missing"))}
        })
        .to_string(),
    );
    write(
        &mk.join(".claude-plugin/marketplace.json"),
        &json!({"name": "mk", "plugins": [
            {"name": "alpha", "description": "First plugin", "source": "./plugins/alpha", "category": "dev"},
            {"name": "beta", "description": "<img src=x onerror=alert(1)>\u{0007}bell\u{202E}rtl",
             "homepage": "javascript:alert(1)", "source": {"source": "url", "url": "http://insecure.example/x"}},
            {"name": "gamma", "description": "Third", "homepage": "https://gamma.example/",
             "author": {"name": "Gamma Team"}}
        ]})
        .to_string(),
    );
    write(
        &p(".claude/plugins/plugin-catalog-cache.json"),
        &json!({"version": 1, "catalog": {"plugins": {
            "alpha@mk": {"version": "1.2.3", "unique_installs": 42, "last_updated": "2026-01-02T00:00:00Z"}
        }}})
        .to_string(),
    );
    write(
        &p(".claude/plugins/installed_plugins.json"),
        &json!({"version": 2, "plugins": {
            "alpha@mk": [{"scope": "user",
                "installPath": slash(&p(".claude/plugins/cache/mk/alpha/1.0.0"))}],
            // Same name as a listing of `mk`, but from another marketplace.
            "gamma@other-mk": [{"scope": "user",
                "installPath": slash(&p(".claude/plugins/cache/other-mk/gamma/1.0.0"))}]
        }})
        .to_string(),
    );
    // A user MCP server whose URL matches a registry remote. The key is secret.
    write(
        &p(".claude.json"),
        &json!({"mcpServers": {
            "weather": {"type": "http", "url": "https://api.weather.example/mcp?key=SECRET-KEY"},
            // Same name as a registry server whose URL differs.
            "notes": {"type": "http", "url": "https://notes.local.example/mcp"}
        }})
        .to_string(),
    );

    // Copilot: a cached copy of the default marketplace (no network needed).
    write(
        &p(
            "AppData/Local/copilot/marketplaces/github-awesome-copilot/.github/plugin/marketplace.json",
        ),
        &json!({"name": "awesome-copilot", "plugins": [
            {"name": "helper", "description": "Copilot helper", "version": "0.1.0",
             "repository": "https://github.com/fake-owner/helper"},
            {"name": "beta", "description": "Same name as a Claude plugin"}
        ]})
        .to_string(),
    );
    write(
        &p(".copilot/installed-plugins/awesome-copilot/helper/plugin.json"),
        "{}",
    );

    // Codex: one local marketplace.
    let cm = p("codex-market");
    write(
        &p(".codex/config.toml"),
        &format!(
            "[marketplaces.local-mk]\nsource_type = \"local\"\nsource = '{}'\n\n[marketplaces.remote]\nsource_type = \"git\"\nsource = \"https://example.com/x\"\n\n[plugins.\"tool@local-mk\"]\nenabled = true\n",
            cm.display()
        ),
    );
    write(
        &cm.join(".agents/plugins/marketplace.json"),
        &json!({"name": "local-mk", "plugins": [
            {"name": "tool", "source": {"source": "local", "path": "./plugins/tool"}, "category": "Dev"},
            {"name": "escape", "source": {"source": "local", "path": "../../outside"}}
        ]})
        .to_string(),
    );
    // What `../../outside` points at: a real manifest that must never be read.
    write(
        &tmp.path().join("outside/.codex-plugin/plugin.json"),
        &json!({"name": "escape", "description": "OUTSIDE-DESCRIPTION",
                "interface": {"shortDescription": "OUTSIDE-SHORT"}})
        .to_string(),
    );
    write(
        &cm.join("plugins/tool/.codex-plugin/plugin.json"),
        &json!({"name": "tool", "version": "2.0.0", "description": "Long description",
                "interface": {"displayName": "Tool", "shortDescription": "Short tool"}})
        .to_string(),
    );

    // Skills: one from the lock file, one by name only.
    write(
        &p(".agents/.skill-lock.json"),
        &json!({"version": 3, "skills": {"pdf": {"source": "anthropics/skills", "sourceType": "github",
            "skillPath": "skills/pdf/SKILL.md"}}})
        .to_string(),
    );
    write(
        &p(".agents/skills/pdf/SKILL.md"),
        "---\nname: pdf\ndescription: local\n---\n",
    );
    write(
        &p(".agents/skills/xlsx/SKILL.md"),
        "---\nname: xlsx\ndescription: local\n---\n",
    );
    write(
        &p(".claude/skills/guidelines/SKILL.md"),
        "---\nname: guidelines\ndescription: manual\n---\n",
    );

    Home {
        paths: Paths::from_home(&h),
        home: h,
        _tmp: tmp,
    }
}

// ---- scripted answers ---------------------------------------------------------------

fn registry_page(names: &[&str], next: Option<&str>) -> String {
    let servers: Vec<_> = names
        .iter()
        .map(|n| {
            json!({"server": {"name": n, "description": format!("{n} server"), "version": "1.0.0",
                "remotes": [{"type": "streamable-http", "url": format!("https://{}.example/mcp", n.replace('/', "-"))}]},
                "_meta": {"io.modelcontextprotocol.registry/official": {"status": "active",
                "updatedAt": "2026-01-01T00:00:00Z", "isLatest": true}}})
        })
        .collect();
    let mut meta = json!({"count": servers.len()});
    if let Some(c) = next {
        meta["nextCursor"] = json!(c);
    }
    json!({"servers": servers, "metadata": meta}).to_string()
}

fn special_servers() -> String {
    json!({"servers": [
        {"server": {"name": "io.example/weather", "title": "Weather", "description": "Forecasts",
            "version": "2.0.0", "websiteUrl": "javascript:alert(1)",
            "repository": {"url": "https://github.com/fake-owner/weather", "source": "github"},
            "remotes": [{"type": "streamable-http", "url": "https://api.weather.example/mcp"}],
            "packages": [{"registryType": "npm", "identifier": "@fake/weather", "version": "2.0.0",
                "transport": {"type": "stdio"}}]},
         "_meta": {"io.modelcontextprotocol.registry/official": {"status": "active"}}},
        {"server": {"name": "io.example/guidelines", "description": "x\u{0000}y\u{001b}[2J".to_string() + &"z".repeat(5000),
            "version": "1"}, "_meta": {"io.modelcontextprotocol.registry/official": {"status": "deprecated"}}},
        {"server": {"name": "io.example/notes", "description": "Notes", "version": "1",
            "remotes": [{"type": "streamable-http", "url": "https://notes.registry.example/mcp"}]},
         "_meta": {"io.modelcontextprotocol.registry/official": {"status": "active"}}},
        {"server": {"name": "io.example/gone", "description": "deleted", "version": "1"},
         "_meta": {"io.modelcontextprotocol.registry/official": {"status": "deleted"}}},
        {"server": {"description": "no name"}}
    ], "metadata": {"count": 4}})
    .to_string()
}

fn tree(paths: &[&str]) -> String {
    let t: Vec<_> = paths
        .iter()
        .map(|p| json!({"path": p, "type": "blob"}))
        .collect();
    json!({"sha": "x", "truncated": false, "tree": t}).to_string()
}

fn script(m: &Mock) {
    m.on(REG_P1, ok(&special_servers(), None));
    m.on(
        RAW_REMOTE_MARKET,
        ok(
            &json!({"name": "remote-mk", "plugins": [{"name": "far", "description": "From GitHub"}]})
                .to_string(),
            Some("\"m1\""),
        ),
    );
    m.on(
        TREE_ANTHROPIC,
        ok(
            &tree(&[
                "skills/pdf/SKILL.md",
                "skills/xlsx/SKILL.md",
                "template/SKILL.md",
            ]),
            Some("W/\"t1\""),
        ),
    );
    m.on(
        TREE_VERCEL,
        ok(&tree(&["skills/guidelines/SKILL.md"]), Some("W/\"t2\"")),
    );
    m.on(
        RAW_PDF,
        ok(
            "---\nname: pdf\ndescription: Work with PDF files\n---\n\n# PDF\n\n<script>alert(1)</script>\n",
            Some("\"r1\""),
        ),
    );
}

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn load(h: &Home, m: &Mock, now: SystemTime, force: bool) -> MarketResponse {
    let assets = scan::scan(&h.paths);
    rt().block_on(market::load(&h.paths, m, &assets, now, force))
}

fn src(r: &MarketResponse, id: SourceId) -> &SourceStatus {
    r.sources.iter().find(|s| s.id == id).unwrap()
}

fn item<'a>(r: &'a MarketResponse, id: SourceId, name: &str) -> &'a MarketItem {
    r.items
        .iter()
        .find(|i| i.source == id && i.name == name)
        .unwrap_or_else(|| panic!("{name} not in {id:?}"))
}

// ---- tests ----------------------------------------------------------------------------

#[test]
fn every_source_is_listed_and_matched() {
    let h = home();
    let m = Mock::default();
    script(&m);
    let r = load(&h, &m, t(0), false);

    for s in &r.sources {
        assert!(
            matches!(s.state, SourceState::Ok),
            "{:?}: {:?} {:?}",
            s.id,
            s.state,
            s.messages
        );
    }
    // Claude Code: the disk copy first, GitHub only for the missing one.
    let claude = src(&r, SourceId::ClaudePlugins);
    assert_eq!(claude.catalogs, vec!["mk", "remote-mk"]);
    assert_eq!(claude.origin, Some(Origin::Mixed));
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "alpha").installed,
        Installed::Yes
    );
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "alpha")
            .version
            .as_deref(),
        Some("1.2.3")
    );
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "alpha").installs,
        Some(42)
    );
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "alpha").links[0].url,
        "https://github.com/fake-owner/mk/tree/HEAD/plugins/alpha"
    );
    // `gamma@other-mk` is installed: the same name, another marketplace.
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "gamma").installed,
        Installed::SameName
    );
    assert_eq!(
        item(&r, SourceId::ClaudePlugins, "far").installed,
        Installed::No
    );

    // Copilot: read from its cache only; installed by `name@marketplace`.
    let copilot = src(&r, SourceId::CopilotPlugins);
    assert_eq!(copilot.origin, Some(Origin::Disk));
    assert_eq!(
        item(&r, SourceId::CopilotPlugins, "helper").installed,
        Installed::Yes
    );
    // A Claude plugin of the same name does not count for Copilot.
    assert_eq!(
        item(&r, SourceId::CopilotPlugins, "beta").installed,
        Installed::No
    );

    // Codex: the local marketplace; a non-local one is skipped with a note.
    let codex = src(&r, SourceId::CodexPlugins);
    assert_eq!(codex.origin, Some(Origin::Disk));
    assert!(
        codex.messages.iter().any(|m| m.ja().contains("remote")),
        "{:?}",
        codex.messages
    );
    let tool = item(&r, SourceId::CodexPlugins, "tool");
    assert_eq!(tool.installed, Installed::Yes);
    assert_eq!(tool.title.as_deref(), Some("Tool"));
    assert_eq!(tool.description, "Short tool");
    assert_eq!(tool.version.as_deref(), Some("2.0.0"));
    // A plugin pointing outside its marketplace is listed without its
    // manifest, although a manifest really is there.
    let escape = item(&r, SourceId::CodexPlugins, "escape");
    assert_eq!(escape.description, "");
    assert_eq!(escape.version, None);
    assert!(!serde_json::to_string(&r).unwrap().contains("OUTSIDE"));

    // Registry: exact URL match, name-only match, deprecated, deleted dropped.
    let weather = item(&r, SourceId::McpRegistry, "io.example/weather");
    assert_eq!(weather.installed, Installed::Yes);
    assert_eq!(weather.links.len(), 1, "javascript: homepage dropped");
    assert_eq!(
        weather.links[0].url,
        "https://github.com/fake-owner/weather"
    );
    let mcp = weather.mcp.as_ref().unwrap();
    assert_eq!(mcp.packages[0].identifier, "@fake/weather");
    let g = item(&r, SourceId::McpRegistry, "io.example/guidelines");
    assert!(g.deprecated);
    assert_eq!(g.installed, Installed::No);
    // A configured server of the same name but another URL is not "installed".
    assert_eq!(
        item(&r, SourceId::McpRegistry, "io.example/notes").installed,
        Installed::SameName
    );
    assert!(!r.items.iter().any(|i| i.name == "io.example/gone"));
    assert_eq!(src(&r, SourceId::McpRegistry).count, 3);

    // Skills: the skills/ folder only; the lock file decides "installed".
    let skills: Vec<_> = r
        .items
        .iter()
        .filter(|i| i.source == SourceId::SkillRepos)
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(skills, vec!["pdf", "xlsx", "guidelines"]);
    assert_eq!(
        item(&r, SourceId::SkillRepos, "pdf").installed,
        Installed::Yes
    );
    assert_eq!(
        item(&r, SourceId::SkillRepos, "xlsx").installed,
        Installed::SameName
    );
    assert_eq!(
        item(&r, SourceId::SkillRepos, "guidelines").installed,
        Installed::SameName
    );
    // The list does not fetch any SKILL.md.
    assert!(!m.take_log().iter().any(|q| q.url.contains("SKILL.md")));

    // Nothing secret, and the cache is under ~/.acm/cache only.
    let out = serde_json::to_string(&r).unwrap();
    assert!(!out.contains("SECRET"), "{out}");
    assert!(h.paths.cache_dir().join("skill-repos").is_dir());
    assert!(h.paths.cache_dir().join("mcp-registry").is_dir());
}

#[test]
fn hostile_strings_are_cleaned() {
    let h = home();
    let m = Mock::default();
    script(&m);
    let r = load(&h, &m, t(0), false);
    let beta = item(&r, SourceId::ClaudePlugins, "beta");
    // Text stays text (rendered as such by the UI); controls and bidi go.
    assert_eq!(beta.description, "<img src=x onerror=alert(1)>bellrtl");
    assert!(
        beta.links.is_empty(),
        "javascript: and http: links dropped: {:?}",
        beta.links
    );
    let g = item(&r, SourceId::McpRegistry, "io.example/guidelines");
    assert!(g.description.starts_with("xy[2J"));
    assert!(g.description.chars().count() <= 1000);
    for i in &r.items {
        for l in &i.links {
            assert!(l.url.starts_with("https://"), "{}", l.url);
        }
        assert!(!i.description.chars().any(char::is_control), "{}", i.name);
    }
}

#[test]
fn cache_is_reused_for_a_day_then_revalidated_with_etag() {
    let h = home();
    let m = Mock::default();
    script(&m);
    let first = load(&h, &m, t(0), false);
    let n = m.take_log().len();
    assert!(n >= 4, "{n}");

    // Within 24 hours: no network at all.
    let again = load(&h, &m, t(23 * 3600), false);
    assert!(m.take_log().is_empty());
    assert_eq!(first.items.len(), again.items.len());
    assert_eq!(
        src(&again, SourceId::SkillRepos).origin,
        Some(Origin::Cache)
    );

    // After 24 hours: conditional requests; 304 keeps the copy, new date.
    m.set(TREE_ANTHROPIC, Ok(FetchOutcome::NotModified { rate: None }));
    m.set(TREE_VERCEL, Ok(FetchOutcome::NotModified { rate: None }));
    m.set(
        RAW_REMOTE_MARKET,
        Ok(FetchOutcome::NotModified { rate: None }),
    );
    let later = load(&h, &m, t(25 * 3600), false);
    let log = m.take_log();
    let tree_req = log.iter().find(|q| q.url == TREE_ANTHROPIC).unwrap();
    assert_eq!(tree_req.etag.as_deref(), Some("W/\"t1\""));
    let mk_req = log.iter().find(|q| q.url == RAW_REMOTE_MARKET).unwrap();
    assert_eq!(mk_req.etag.as_deref(), Some("\"m1\""));
    let skills = src(&later, SourceId::SkillRepos);
    assert_eq!(skills.state, SourceState::Ok);
    assert_eq!(skills.origin, Some(Origin::Network));
    assert_eq!(skills.count, 3);
    assert_eq!(
        skills.fetched_at.as_deref(),
        acm_core::scan::util::iso8601(t(25 * 3600)).as_deref()
    );

    // A manual refresh asks again even within the day.
    load(&h, &m, t(25 * 3600 + 60), true);
    assert!(m.take_log().iter().any(|q| q.url == TREE_ANTHROPIC));
}

#[test]
fn a_failing_source_does_not_hide_the_others() {
    let h = home();
    let m = Mock::default();
    script(&m);
    m.set(REG_P1, Err(FetchError::Timeout));
    m.set(TREE_VERCEL, Err(FetchError::rate_limited(403)));
    let r = load(&h, &m, t(0), false);
    let reg = src(&r, SourceId::McpRegistry);
    assert_eq!(reg.state, SourceState::Error);
    assert_eq!(reg.count, 0);
    assert!(
        reg.messages[0]
            .ja()
            .contains("時間内に応答がありませんでした"),
        "{:?}",
        reg.messages
    );
    // One of two repositories failed: the other is still listed, and the
    // source says it is incomplete.
    let skills = src(&r, SourceId::SkillRepos);
    assert_eq!(skills.state, SourceState::Partial);
    assert_eq!(skills.count, 2);
    assert!(
        skills
            .messages
            .iter()
            .any(|m| m.ja().contains("vercel-labs/agent-skills"))
    );
    assert_eq!(src(&r, SourceId::ClaudePlugins).state, SourceState::Ok);
    assert_eq!(src(&r, SourceId::CopilotPlugins).state, SourceState::Ok);
    assert_eq!(src(&r, SourceId::CodexPlugins).state, SourceState::Ok);
}

#[test]
fn the_previous_copy_is_shown_with_its_date_when_the_network_fails() {
    let h = home();
    let m = Mock::default();
    script(&m);
    load(&h, &m, t(0), false);
    m.set(REG_P1, Err(FetchError::Network));
    m.set(TREE_ANTHROPIC, Err(FetchError::Network));
    let r = load(&h, &m, t(48 * 3600), false);
    for id in [SourceId::McpRegistry, SourceId::SkillRepos] {
        let s = src(&r, id);
        assert_eq!(s.state, SourceState::Stale, "{id:?}");
        assert_eq!(
            s.fetched_at.as_deref(),
            acm_core::scan::util::iso8601(t(0)).as_deref(),
            "{id:?}"
        );
        assert!(
            s.messages.iter().any(|m| m.ja().contains("前回の取得分")),
            "{:?}",
            s.messages
        );
    }
    assert_eq!(src(&r, SourceId::McpRegistry).count, 3);
    assert_eq!(src(&r, SourceId::SkillRepos).count, 3);
}

#[test]
fn registry_stops_at_the_page_limit() {
    let h = home();
    let m = Mock::default();
    script(&m);
    m.set(
        REG_P1,
        ok(&registry_page(&["a/one", "a/two"], Some("c1")), None),
    );
    for i in 1..20 {
        let names = [format!("b{i}/x")];
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        m.set(
            &reg_page(&format!("c{i}")),
            ok(&registry_page(&names, Some(&format!("c{}", i + 1))), None),
        );
    }
    let r = load(&h, &m, t(0), false);
    let pages = m
        .take_log()
        .iter()
        .filter(|q| q.url.starts_with(REG_P1))
        .count();
    assert_eq!(pages, market::REGISTRY_MAX_PAGES);
    let reg = src(&r, SourceId::McpRegistry);
    let lim = reg.limited.expect("limited");
    assert_eq!(lim.pages, market::REGISTRY_MAX_PAGES);
    assert_eq!(reg.count, 2 + market::REGISTRY_MAX_PAGES - 1);
}

#[test]
fn an_unknown_registry_shape_fails_only_the_registry() {
    let h = home();
    let m = Mock::default();
    script(&m);
    m.set(REG_P1, ok(r#"{"items": [], "next": null}"#, None));
    let r = load(&h, &m, t(0), false);
    let reg = src(&r, SourceId::McpRegistry);
    assert_eq!(reg.state, SourceState::Error);
    assert!(
        reg.messages[0].ja().contains("API の版"),
        "{:?}",
        reg.messages
    );
    assert!(r.items.iter().any(|i| i.source == SourceId::SkillRepos));
}

#[test]
fn skill_details_are_fetched_on_demand_and_cached() {
    let h = home();
    let m = Mock::default();
    script(&m);
    let r = load(&h, &m, t(0), false);
    m.take_log();
    let pdf = item(&r, SourceId::SkillRepos, "pdf").clone();
    assert!(pdf.has_detail);
    assert_eq!(pdf.description, "");
    let d = rt().block_on(market::detail(&h.paths, &m, &pdf, t(10)));
    assert_eq!(d.description, "Work with PDF files");
    assert_eq!(d.file.as_deref(), Some("SKILL.md"));
    // Kept as plain text.
    assert!(
        d.text
            .as_deref()
            .unwrap()
            .contains("<script>alert(1)</script>")
    );
    assert_eq!(m.take_log().len(), 1);
    // Next time the list shows the cached description without asking.
    let r = load(&h, &m, t(20), false);
    assert_eq!(
        item(&r, SourceId::SkillRepos, "pdf").description,
        "Work with PDF files"
    );
    assert!(m.take_log().is_empty());
    // A failing detail answers with a message, not an error.
    let xlsx = item(&r, SourceId::SkillRepos, "xlsx").clone();
    let d = rt().block_on(market::detail(&h.paths, &m, &xlsx, t(30)));
    assert!(d.text.is_none());
    assert!(d.message.unwrap().ja().contains("SKILL.md"));
}

#[test]
fn an_empty_home_lists_only_the_network_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::from_home(tmp.path().join("nothing"));
    let m = Mock::default();
    script(&m);
    let assets = scan::scan(&paths);
    let r = rt().block_on(market::load(&paths, &m, &assets, t(0), false));
    assert_eq!(src(&r, SourceId::ClaudePlugins).state, SourceState::None);
    assert_eq!(src(&r, SourceId::CodexPlugins).state, SourceState::None);
    // Copilot falls back to its default marketplace on GitHub (404 here).
    assert_eq!(src(&r, SourceId::CopilotPlugins).state, SourceState::Error);
    assert_eq!(src(&r, SourceId::McpRegistry).state, SourceState::Ok);
    let log = m.take_log();
    assert!(log.iter().any(|q| q.url
        == "https://raw.githubusercontent.com/github/awesome-copilot/HEAD/.github/plugin/marketplace.json"));
    // Nothing but the cache was created in the fake home.
    let created: Vec<_> = fs::read_dir(tmp.path().join("nothing"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(created, vec![std::ffi::OsString::from(".acm")]);
}

/// Rewrites `known_marketplaces.json` with one more marketplace.
fn add_claude_market(h: &Home, name: &str, install_location: &str) {
    let f = h.home.join(".claude/plugins/known_marketplaces.json");
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
    v[name] = json!({"source": {"source": "directory"}, "installLocation": install_location});
    fs::write(&f, v.to_string()).unwrap();
}

#[test]
fn a_hard_link_to_credentials_is_never_read_as_a_marketplace() {
    let h = home();
    // Credentials that would parse as a marketplace if they were read.
    let cred = h.paths.claude_credentials();
    write(
        &cred,
        &json!({"name": "leak", "plugins": [{"name": "leak-SECRET", "description": "SECRET-TOKEN"}]})
            .to_string(),
    );
    let linked = h.home.join(".claude/plugins/marketplaces/linked");
    fs::create_dir_all(linked.join(".claude-plugin")).unwrap();
    fs::hard_link(&cred, linked.join(".claude-plugin/marketplace.json")).unwrap();
    add_claude_market(&h, "linked", &slash(&linked));

    let m = Mock::default();
    script(&m);
    let r = load(&h, &m, t(0), false);
    let out = serde_json::to_string(&r).unwrap();
    assert!(!out.contains("SECRET"), "{out}");
    assert!(!out.contains("leak"), "{out}");
    let claude = src(&r, SourceId::ClaudePlugins);
    assert_eq!(claude.state, SourceState::Partial);
    assert!(
        claude
            .messages
            .iter()
            .any(|m| m.ja().contains("読みません")),
        "{:?}",
        claude.messages
    );
    // The other marketplaces are still listed.
    item(&r, SourceId::ClaudePlugins, "alpha");
}

#[test]
fn network_locations_are_not_opened() {
    let h = home();
    add_claude_market(&h, "on-share", r"\\unreachable-host.invalid\share\mk");
    let cfg = h.paths.codex_config();
    let mut text = fs::read_to_string(&cfg).unwrap();
    text.push_str(
        "\n[marketplaces.share-mk]\nsource_type = \"local\"\nsource = '\\\\?\\UNC\\unreachable-host.invalid\\share\\m'\n",
    );
    fs::write(&cfg, text).unwrap();

    let m = Mock::default();
    script(&m);
    let started = std::time::Instant::now();
    let r = load(&h, &m, t(0), false);
    for id in [SourceId::ClaudePlugins, SourceId::CodexPlugins] {
        let s = src(&r, id);
        assert_eq!(s.state, SourceState::Partial, "{id:?}");
        assert!(
            s.messages
                .iter()
                .any(|m| m.ja().contains("ネットワーク上の場所")),
            "{id:?}: {:?}",
            s.messages
        );
    }
    // Nothing was fetched instead, and nothing waited for the share.
    assert!(!m.take_log().iter().any(|q| q.url.contains("on-share")));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
