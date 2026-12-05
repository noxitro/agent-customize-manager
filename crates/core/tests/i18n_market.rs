//! The marketplace's sentences in both languages, offline: every
//! [`FetchError`] and every failure path of the five sources and of the
//! details has an English sentence without Japanese, and no sentence names a
//! button of the screen.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use acm_core::market::cache::{Cache, Entry, unix};
use acm_core::market::model::{MarketDetail, MarketItem, MarketResponse, SourceId};
use acm_core::market::net::{Fetch, FetchError, FetchOutcome, FetchRequest, HttpFetcher, Policy};
use acm_core::market::{self};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::{Lang, Localize, Text, has_japanese};
use serde_json::json;

// ---- scripted network -------------------------------------------------------------

type Answer = Result<FetchOutcome, FetchError>;

/// Answers by exact URL; the last answer of a URL repeats. Unknown URLs fail
/// with `NotFound`.
#[derive(Default)]
struct Mock {
    routes: Mutex<HashMap<String, Vec<Answer>>>,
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
        async move { answer }
    }
}

fn ok(body: &str) -> Answer {
    Ok(FetchOutcome::Fresh {
        body: body.as_bytes().to_vec(),
        etag: None,
        last_modified: None,
        rate: None,
    })
}

const REG_P1: &str =
    "https://registry.modelcontextprotocol.io/v0.1/servers?limit=100&version=latest";
const TREE_ANTHROPIC: &str =
    "https://api.github.com/repos/anthropics/skills/git/trees/HEAD?recursive=1";
const TREE_VERCEL: &str =
    "https://api.github.com/repos/vercel-labs/agent-skills/git/trees/HEAD?recursive=1";
const RAW_PDF: &str =
    "https://raw.githubusercontent.com/anthropics/skills/HEAD/skills/pdf/SKILL.md";

fn reg_page(cursor: &str) -> String {
    format!("{REG_P1}&cursor={cursor}")
}

fn raw(repo: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/HEAD/{path}")
}

fn registry_page(names: &[&str], next: Option<&str>) -> String {
    let servers: Vec<_> = names
        .iter()
        .map(|n| json!({"server": {"name": n, "description": "d", "version": "1"}}))
        .collect();
    let mut meta = json!({"count": servers.len()});
    if let Some(c) = next {
        meta["nextCursor"] = json!(c);
    }
    json!({"servers": servers, "metadata": meta}).to_string()
}

fn tree(paths: &[&str], truncated: bool) -> String {
    let t: Vec<_> = paths
        .iter()
        .map(|p| json!({"path": p, "type": "blob"}))
        .collect();
    json!({"sha": "x", "truncated": truncated, "tree": t}).to_string()
}

// ---- fake home ----------------------------------------------------------------------

/// A home of ASCII names only (shown as `~/…`).
struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("home");
        fs::create_dir_all(&root).unwrap();
        Home {
            paths: Paths::from_home(&root),
            root,
            _tmp: tmp,
        }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn write(&self, path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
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

fn load<F: Fetch>(h: &Home, f: &F, now: SystemTime) -> MarketResponse {
    let assets = scan::scan(&h.paths);
    rt().block_on(market::load(&h.paths, f, &assets, now, false))
}

fn detail<F: Fetch>(h: &Home, f: &F, item: &MarketItem, now: SystemTime) -> MarketDetail {
    rt().block_on(market::detail(&h.paths, f, item, now))
}

fn messages(r: &MarketResponse) -> Vec<Text> {
    r.sources.iter().flat_map(|s| s.messages.clone()).collect()
}

fn item<'a>(r: &'a MarketResponse, id: SourceId, name: &str) -> &'a MarketItem {
    r.items
        .iter()
        .find(|i| i.source == id && i.name == name)
        .unwrap_or_else(|| panic!("{name} not in {id:?}"))
}

// ---- checks ---------------------------------------------------------------------------

/// Both languages say something, the English holds no Japanese (nor the
/// Japanese copied over), and no sentence names a button of the screen.
fn assert_english(t: &Text) {
    assert!(!t.ja().is_empty() && !t.en().is_empty(), "{t:?}");
    assert!(!has_japanese(t.en()), "{t:?}");
    if has_japanese(t.ja()) {
        assert_ne!(t.ja(), t.en(), "{t:?}");
    }
    for button in ["「更新」", "再取得"] {
        assert!(!t.ja().contains(button), "{t:?}");
    }
    assert!(!t.en().contains("Refresh"), "{t:?}");
}

/// Every sentence is checked, and each of `want` (part of the Japanese of a
/// path) was seen, so the path was taken.
fn check(all: &[Text], want: &[&str]) {
    assert!(!all.is_empty());
    for t in all {
        assert_english(t);
    }
    for w in want {
        assert!(
            all.iter().any(|t| t.ja().contains(w)),
            "{w:?} not among {:#?}",
            all.iter().map(Text::ja).collect::<Vec<_>>()
        );
    }
}

/// The sentence whose Japanese contains `ja`.
fn find<'a>(all: &'a [Text], ja: &str) -> &'a Text {
    all.iter()
        .find(|t| t.ja().contains(ja))
        .unwrap_or_else(|| panic!("{ja:?} not found"))
}

// ---- FetchError -------------------------------------------------------------------------

/// No wildcard: a new variant fails to compile here until it has a sample.
fn variant_index(e: &FetchError) -> usize {
    match e {
        FetchError::NotAllowed => 0,
        FetchError::Redirect => 1,
        FetchError::TooLarge => 2,
        FetchError::Timeout => 3,
        FetchError::NotFound => 4,
        FetchError::RateLimited { .. } => 5,
        FetchError::Status(_) => 6,
        FetchError::Network => 7,
    }
}

const VARIANTS: usize = 8;

fn samples() -> Vec<FetchError> {
    vec![
        FetchError::NotAllowed,
        FetchError::Redirect,
        FetchError::TooLarge,
        FetchError::Timeout,
        FetchError::NotFound,
        FetchError::rate_limited(403),
        FetchError::rate_limited(429),
        FetchError::Status(500),
        FetchError::Network,
    ]
}

#[test]
fn every_fetch_error_has_english() {
    let all = samples();
    let mut seen: Vec<usize> = all.iter().map(variant_index).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, (0..VARIANTS).collect::<Vec<_>>());
    for e in &all {
        let t = e.text();
        assert_english(&t);
        assert!(has_japanese(t.ja()), "{t:?}");
        // The logs use the Japanese.
        assert_eq!(e.to_string(), t.ja());
        assert_eq!(e.localize(Lang::Ja), t.ja());
        assert_eq!(e.localize(Lang::En), t.en());
    }
    let t = FetchError::rate_limited(429).text();
    assert_eq!(
        t.ja(),
        "回数の上限に達した可能性があります(HTTP 429)。しばらくしてから取得し直してください"
    );
    assert!(t.en().contains("(HTTP 429)"), "{t:?}");
    let t = FetchError::Status(502).text();
    assert_eq!(t.ja(), "取得できませんでした(HTTP 502)");
    assert!(t.en().contains("(HTTP 502)"), "{t:?}");
}

// ---- the sources ------------------------------------------------------------------------

#[test]
fn broken_marketplaces_are_said_in_english() {
    let h = Home::new();
    let m = Mock::default();

    // Claude Code.
    let cred = h.paths.claude_credentials();
    h.write(&cred, r#"{"name": "leak", "plugins": []}"#);
    let denied = h.p("mk-denied/.claude-plugin/marketplace.json");
    fs::create_dir_all(denied.parent().unwrap()).unwrap();
    fs::hard_link(&cred, &denied).unwrap();
    h.write(
        &h.p("mk-shape/.claude-plugin/marketplace.json"),
        r#"{"name": "mk-shape"}"#,
    );
    h.write(&h.p("mk-json/.claude-plugin/marketplace.json"), "{not json");
    fs::create_dir_all(h.p("mk-dir/.claude-plugin/marketplace.json")).unwrap();
    h.write(
        &h.paths.claude_known_marketplaces(),
        &json!({
            "on-share": {"installLocation": r"\\unreachable-host.invalid\share\mk"},
            "mk-shape": {"installLocation": slash(&h.p("mk-shape"))},
            "mk-json": {"installLocation": slash(&h.p("mk-json"))},
            "mk-dir": {"installLocation": slash(&h.p("mk-dir"))},
            "mk-denied": {"installLocation": slash(&h.p("mk-denied"))},
            "nowhere": {"installLocation": slash(&h.p("missing"))},
            "gh-timeout": {"source": {"source": "github", "repo": "fake-owner/gh-timeout"}},
            "gh-shape": {"source": {"source": "github", "repo": "fake-owner/gh-shape"}}
        })
        .to_string(),
    );
    let claude_file = ".claude-plugin/marketplace.json";
    m.on(
        &raw("fake-owner/gh-timeout", claude_file),
        Err(FetchError::Timeout),
    );
    m.on(&raw("fake-owner/gh-shape", claude_file), ok("<html>"));

    // Copilot: registered in settings.json, and copies in its cache.
    let dir = |name: &str| json!({"source": {"source": "directory", "path": slash(&h.p(name))}});
    h.write(
        &h.paths.copilot_settings(),
        &json!({"extraKnownMarketplaces": {
            "c-share": {"source": {"source": "directory", "path": r"\\unreachable-host.invalid\s"}},
            "c-npm": {"source": {"source": "npm", "package": "x"}},
            "c-svn": {"source": {"source": "svn", "url": "svn://example.com/x"}},
            "c-git": {"source": {"source": "git", "url": "https://example.com/x.git"}},
            "c-missing": dir("c-missing"),
            "c-json": dir("c-json"),
            "c-shape": dir("c-shape"),
            "c-404": {"source": {"source": "github", "repo": "fake-owner/c-404"}},
            "c-html": {"source": {"source": "github", "repo": "fake-owner/c-html"}}
        }})
        .to_string(),
    );
    let copilot_file = ".github/plugin/marketplace.json";
    h.write(&h.p("c-json").join(copilot_file), "{bad");
    h.write(&h.p("c-shape").join(copilot_file), r#"{"name": "c-shape"}"#);
    m.on(&raw("fake-owner/c-html", copilot_file), ok("<html>"));
    let copies = h.paths.copilot_marketplaces();
    h.write(&copies.join("cache-json").join(copilot_file), "{bad");
    h.write(
        &copies.join("cache-shape").join(copilot_file),
        r#"{"name": "cache-shape"}"#,
    );

    // Codex.
    let local = |name: &str, dir: &str| {
        format!(
            "[marketplaces.{name}]\nsource_type = \"local\"\nsource = '{}'\n\n",
            slash(&h.p(dir))
        )
    };
    let mut toml = String::from(
        "[marketplaces.git-mk]\nsource_type = \"git\"\nsource = \"https://example.com/x\"\n\n\
         [marketplaces.svn-mk]\nsource_type = \"svn\"\nsource = \"https://example.com/x\"\n\n\
         [marketplaces.share-mk]\nsource_type = \"local\"\nsource = '\\\\?\\UNC\\unreachable-host.invalid\\share\\m'\n\n\
         [marketplaces.no-source]\nsource_type = \"local\"\n\n",
    );
    toml += &local("missing-mk", "codex-missing");
    toml += &local("json-mk", "codex-json");
    toml += &local("shape-mk", "codex-shape");
    h.write(&h.paths.codex_config(), &toml);
    let codex_file = ".agents/plugins/marketplace.json";
    h.write(&h.p("codex-json").join(codex_file), "{bad");
    h.write(&h.p("codex-shape").join(codex_file), r#"{"name": "x"}"#);

    // The registry and the skill repositories.
    m.on(REG_P1, ok(r#"{"items": [], "next": null}"#));
    m.on(TREE_ANTHROPIC, ok("{}"));
    m.on(TREE_VERCEL, Err(FetchError::rate_limited(403)));

    let response = load(&h, &m, t(0));
    // The rows say it too, without the marketplace's name in front.
    for row in response.sources.iter().flat_map(|s| &s.markets) {
        for t in row.messages.iter().chain(&row.reason) {
            assert_english(t);
        }
    }
    let all = messages(&response);
    check(
        &all,
        &[
            "on-share: ネットワーク上の場所にあるため読みません",
            "mk-shape: marketplace.json の形式が想定と違います",
            "mk-json/.claude-plugin/marketplace.json を読めませんでした(JSON の形式が正しくありません)",
            "mk-dir/.claude-plugin/marketplace.json を読めませんでした",
            "mk-denied/.claude-plugin/marketplace.json は読みません(認証情報の可能性があるため)",
            "nowhere: 手元に写しが無く、GitHub の場所も分かりません",
            "gh-timeout: 時間内に応答がありませんでした",
            "gh-shape: marketplace.json の形式が想定と違います",
            "c-share: ネットワーク上の場所にあるため読みません",
            "Copilot が受け付けない種類の項目(「c-npm」)があります。このままだと、Copilot は settings.json で足した marketplace をすべて読みません",
            "c-svn: この種類の marketplace は読めません(Copilot が受け付けるか、acm は確かめていません)",
            "c-git: 手元に写しがありません。acm が取りに行くのは GitHub のものだけです",
            "c-json/.github/plugin/marketplace.json を読めませんでした(JSON の形式が正しくありません)",
            "c-missing: marketplace.json が見つかりません",
            "c-json: marketplace.json が見つかりません",
            "c-shape: marketplace.json の形式が想定と違います",
            "c-404: 見つかりませんでした(HTTP 404)",
            "c-html: marketplace.json の形式が想定と違います",
            "awesome-copilot: 見つかりませんでした(HTTP 404)",
            "cache-json/.github/plugin/marketplace.json を読めませんでした(JSON の形式が正しくありません)",
            "cache-shape/.github/plugin/marketplace.json: marketplace.json の形式が想定と違います",
            "git-mk: 手元に写しがありません(Codex がまだ取得していないか、消されています)",
            "svn-mk: 種類「svn」の marketplace は読めません(手元のフォルダーと git のものだけ対応)",
            "share-mk: ネットワーク上の場所にあるため読みません",
            "no-source: 場所(source)がありません",
            "missing-mk: marketplace.json が見つかりません",
            "codex-json/.agents/plugins/marketplace.json を読めませんでした(JSON の形式が正しくありません)",
            "shape-mk: marketplace.json の形式が想定と違います",
            "MCP Registry: 応答の形式が想定と違います(API の版が変わった可能性があります)",
            "anthropics/skills: 応答の形式が想定と違います",
            "vercel-labs/agent-skills: 回数の上限に達した可能性があります(HTTP 403)。しばらくしてから取得し直してください",
        ],
    );
    // The names and the paths stay as they are in the English.
    let t = find(&all, "svn-mk: ");
    assert!(
        t.en().starts_with("svn-mk: ") && t.en().contains("“svn”"),
        "{t:?}"
    );
    let t = find(&all, "mk-denied/");
    assert!(
        t.en()
            .contains("~/mk-denied/.claude-plugin/marketplace.json"),
        "{t:?}"
    );
}

#[test]
fn a_network_that_allows_nothing_is_said_in_english() {
    let h = Home::new();
    h.write(
        &h.paths.claude_known_marketplaces(),
        &json!({"gh": {"source": {"source": "github", "repo": "fake-owner/gh"}}}).to_string(),
    );
    h.write(&h.paths.copilot_settings(), "{bad");
    h.write(&h.paths.codex_config(), "not = [toml");
    let f = HttpFetcher::new(Policy::deny_all()).unwrap();
    let all = messages(&load(&h, &f, t(0)));
    check(
        &all,
        &[
            "MCP Registry: 許可していない接続先です",
            "anthropics/skills: 許可していない接続先です",
            "vercel-labs/agent-skills: 許可していない接続先です",
            "gh: 許可していない接続先です",
            "awesome-copilot: 許可していない接続先です",
            "~/.copilot/settings.json を読めませんでした(JSON の形式が正しくありません)",
            "~/.codex/config.toml を読めませんでした(TOML の形式が正しくありません)",
        ],
    );
}

#[test]
fn broken_or_missing_settings_are_said_in_english() {
    let m = Mock::default();

    // Nothing registered anywhere.
    let empty = Home::new();
    let mut all = messages(&load(&empty, &m, t(0)));

    // known_marketplaces.json that does not parse; Codex without marketplaces.
    let h = Home::new();
    h.write(&h.paths.claude_known_marketplaces(), "{bad");
    h.write(&h.paths.codex_config(), "[other]\nx = 1\n");
    all.extend(messages(&load(&h, &m, t(0))));

    // known_marketplaces.json that is not an object; an unreadable config.toml.
    let h = Home::new();
    h.write(&h.paths.claude_known_marketplaces(), "[]");
    fs::create_dir_all(h.paths.codex_config()).unwrap();
    all.extend(messages(&load(&h, &m, t(0))));

    check(
        &all,
        &[
            "Claude Code に登録された marketplace はありません",
            "Codex の設定(config.toml)が見つかりません",
            "MCP Registry: 見つかりませんでした(HTTP 404)",
            "~/.claude/plugins/known_marketplaces.json を読めませんでした(JSON の形式が正しくありません)",
            "Codex に登録された marketplace はありません",
            "known_marketplaces.json: marketplace.json の形式が想定と違います",
            "~/.codex/config.toml を読めませんでした",
        ],
    );
}

#[test]
fn registry_pages_and_its_cache_are_said_in_english() {
    let mut all = Vec::new();

    // One page, then a failure: what was fetched is listed.
    let h = Home::new();
    let m = Mock::default();
    m.on(REG_P1, ok(&registry_page(&["a/one"], Some("c1"))));
    m.on(&reg_page("c1"), Err(FetchError::Timeout));
    // A tree that GitHub cut short.
    m.on(TREE_ANTHROPIC, ok(&tree(&["skills/a/SKILL.md"], true)));
    let one = messages(&load(&h, &m, t(0)));
    let p = find(&one, "途中までしか取得できませんでした");
    assert_eq!(
        p.ja(),
        "MCP Registry: 途中までしか取得できませんでした(1 ページ)。時間内に応答がありませんでした"
    );
    assert!(p.en().contains("(1 page)"), "{p:?}");
    all.extend(one);

    // Two pages, then a failure.
    let h = Home::new();
    let m = Mock::default();
    m.on(REG_P1, ok(&registry_page(&["a/one"], Some("c1"))));
    m.on(&reg_page("c1"), ok(&registry_page(&["a/two"], Some("c2"))));
    m.on(&reg_page("c2"), Err(FetchError::Network));
    let two = messages(&load(&h, &m, t(0)));
    let p = find(&two, "途中までしか取得できませんでした");
    assert!(p.ja().contains("(2 ページ)"), "{p:?}");
    assert!(p.en().contains("(2 pages)"), "{p:?}");
    all.extend(two);

    // A 304 to a request without validators.
    let h = Home::new();
    let m = Mock::default();
    m.on(REG_P1, Ok(FetchOutcome::NotModified { rate: None }));
    let nm = messages(&load(&h, &m, t(0)));
    assert_eq!(
        find(&nm, "MCP Registry").ja(),
        "MCP Registry: 取得できませんでした"
    );
    all.extend(nm);

    // A fresh cache entry that cannot be read.
    let h = Home::new();
    let key = format!("{REG_P1}#pages={}", market::REGISTRY_MAX_PAGES);
    Cache::new(h.paths.cache_dir())
        .store(
            SourceId::McpRegistry.slug(),
            &Entry {
                url: key,
                fetched_at: unix(t(0)),
                etag: None,
                last_modified: None,
                body: "not json".into(),
            },
        )
        .unwrap();
    all.extend(messages(&load(&h, &Mock::default(), t(60))));

    check(
        &all,
        &[
            "anthropics/skills: ファイルが多いため、GitHub が一覧の一部だけを返しました",
            "MCP Registry: キャッシュを読めませんでした。取得し直してください",
        ],
    );
}

#[test]
fn previous_copies_and_unsaved_caches_are_said_in_english() {
    let h = Home::new();
    h.write(
        &h.paths.claude_known_marketplaces(),
        &json!({"gh": {"source": {"source": "github", "repo": "fake-owner/gh"}}}).to_string(),
    );
    let gh = raw("fake-owner/gh", ".claude-plugin/marketplace.json");
    let m = Mock::default();
    m.on(REG_P1, ok(&registry_page(&["a/one"], None)));
    m.on(TREE_ANTHROPIC, ok(&tree(&["skills/pdf/SKILL.md"], false)));
    m.on(&gh, ok(r#"{"name": "gh", "plugins": [{"name": "p"}]}"#));
    load(&h, &m, t(0));
    // Two days later the network fails: the copies are shown with why.
    m.set(REG_P1, Err(FetchError::Network));
    m.set(TREE_ANTHROPIC, Err(FetchError::Network));
    m.set(&gh, Err(FetchError::Status(500)));
    let mut all = messages(&load(&h, &m, t(48 * 3600)));

    // A cache that cannot be written: listed anyway, with a note.
    let h = Home::new();
    let cache = h.paths.cache_dir();
    for source in [SourceId::McpRegistry, SourceId::SkillRepos] {
        h.write(&cache.join(source.slug()), "not a folder");
    }
    m.set(REG_P1, ok(&registry_page(&["a/one"], None)));
    m.set(TREE_ANTHROPIC, ok(&tree(&["skills/pdf/SKILL.md"], false)));
    all.extend(messages(&load(&h, &m, t(0))));

    check(
        &all,
        &[
            "registry.modelcontextprotocol.io: 取得できなかったため、前回の取得分を表示しています。接続できませんでした",
            "anthropics/skills: 取得できなかったため、前回の取得分を表示しています。接続できませんでした",
            "gh: 取得できなかったため、前回の取得分を表示しています。取得できませんでした(HTTP 500)",
            "registry.modelcontextprotocol.io: 取得した内容をキャッシュに保存できませんでした",
            "anthropics/skills: 取得した内容をキャッシュに保存できませんでした",
        ],
    );
    let s = find(&all, "gh: 取得できなかったため");
    assert!(
        s.en().starts_with("gh: ") && s.en().contains("(HTTP 500)"),
        "{s:?}"
    );
}

#[test]
fn details_that_cannot_be_fetched_are_said_in_english() {
    let h = Home::new();
    let m = Mock::default();
    m.on(
        TREE_ANTHROPIC,
        ok(&tree(
            &["skills/pdf/SKILL.md", "skills/xlsx/SKILL.md"],
            false,
        )),
    );
    m.on(RAW_PDF, ok("---\nname: pdf\ndescription: PDF\n---\n"));
    let r = load(&h, &m, t(0));
    let pdf = item(&r, SourceId::SkillRepos, "pdf").clone();
    let xlsx = item(&r, SourceId::SkillRepos, "xlsx").clone();

    let mut all = Vec::new();
    // Never fetched: why.
    all.extend(detail(&h, &m, &xlsx, t(0)).message);
    // Fetched once, then the network fails: the copy, with why.
    assert!(detail(&h, &m, &pdf, t(0)).message.is_none());
    m.set(RAW_PDF, Err(FetchError::Network));
    let d = detail(&h, &m, &pdf, t(48 * 3600));
    assert_eq!(d.description, "PDF");
    all.extend(d.message);

    check(
        &all,
        &[
            "SKILL.md を取得できませんでした。見つかりませんでした(HTTP 404)",
            "取得できなかったため、前回の取得分を表示しています。接続できませんでした",
        ],
    );
}
