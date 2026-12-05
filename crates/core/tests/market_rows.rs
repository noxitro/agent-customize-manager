//! The rows of the marketplaces (stage M, `market::catalogs`): each harness's
//! kinds, layers, states, times and counts in a fake home with a scripted
//! network, Copilot's own list laid over them, and the links inside a copy
//! that are never followed. No process is started and no real network used.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use acm_core::market::catalogs::{self, CopilotGuard, CopilotListed};
use acm_core::market::manage;
use acm_core::market::model::{
    AutoUpdate, FetchedBasis, InstalledCount, MarketResponse, MarketSourceKind, Marketplace,
    MarketplaceLayer, MarketplaceState, SourceId, SourceState, SourceStatus,
};
use acm_core::market::net::{Fetch, FetchError, FetchOutcome, FetchRequest};
use acm_core::market::{self};
use acm_core::model::{CliFound, CliState, HarnessId};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::scan;

// ---- helpers ------------------------------------------------------------------

type Answer = Result<FetchOutcome, FetchError>;

/// Answers by exact URL (unknown ones: `NotFound`); every request is logged.
#[derive(Default)]
struct Mock {
    routes: Mutex<HashMap<String, Answer>>,
    log: Mutex<Vec<String>>,
}

impl Mock {
    fn set(&self, url: &str, a: Answer) {
        self.routes.lock().unwrap().insert(url.to_string(), a);
    }

    /// The requests for raw files since the last call.
    fn raw_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
            .into_iter()
            .filter(|u| u.starts_with("https://raw.githubusercontent.com/"))
            .collect()
    }
}

impl Fetch for Mock {
    fn get(&self, req: FetchRequest) -> impl Future<Output = Answer> + Send {
        let answer = self
            .routes
            .lock()
            .unwrap()
            .get(&req.url)
            .cloned()
            .unwrap_or(Err(FetchError::NotFound));
        self.log.lock().unwrap().push(req.url);
        async move { answer }
    }
}

fn ok(v: Value) -> Answer {
    Ok(FetchOutcome::Fresh {
        body: v.to_string().into_bytes(),
        etag: None,
        last_modified: None,
        rate: None,
    })
}

fn raw(repo: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/HEAD/{path}")
}

/// 2027-01-15T08:00:00Z
const BASE: u64 = 1_800_000_000;

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(BASE + secs)
}

struct Home {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
}

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        fs::create_dir_all(&home).unwrap();
        // No CLI of this PC is looked up from these tests.
        Home {
            paths: Paths::from_home(&home).with_cli_path(""),
            home,
            _tmp: tmp,
        }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.p(rel);
        write(&p, text);
        p
    }

    fn json(&self, rel: &str, v: &Value) -> PathBuf {
        self.write(rel, &v.to_string())
    }

    fn slash(&self, rel: &str) -> String {
        slash(&self.p(rel))
    }

    fn rows(&self, h: HarnessId) -> Vec<Marketplace> {
        catalogs::read(&self.paths, &SafeFs::new(&self.paths), h).into_rows()
    }

    fn load(&self, m: &Mock, now: SystemTime, force: bool) -> MarketResponse {
        let mut assets = scan::scan(&self.paths);
        assets.cli = CliFound {
            claude: CliState::Ready,
            copilot: CliState::Ready,
            git: CliState::Ready,
            codex: CliState::Ready,
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(market::load(&self.paths, m, &assets, now, force))
    }
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn touch(file: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(file).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

fn row<'a>(rows: &'a [Marketplace], name: &str) -> &'a Marketplace {
    rows.iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("{name} not among {:?}", names(rows)))
}

fn names(rows: &[Marketplace]) -> Vec<&str> {
    rows.iter().map(|m| m.name.as_str()).collect()
}

fn src(r: &MarketResponse, id: SourceId) -> &SourceStatus {
    r.sources.iter().find(|s| s.id == id).unwrap()
}

fn said(m: &Marketplace, ja: &str) -> bool {
    m.messages.iter().any(|t| t.ja().contains(ja))
}

fn reason(m: &Marketplace) -> &str {
    m.reason.as_ref().map_or("", |t| t.ja())
}

fn manifest(name: &str, plugins: &[&str]) -> Value {
    json!({
        "name": name,
        "owner": {"name": format!("{name} owner")},
        "plugins": plugins.iter().map(|p| json!({"name": p, "source": format!("./plugins/{p}")})).collect::<Vec<_>>()
    })
}

fn count(plugins: u32, user: u32, project: u32, local: u32) -> InstalledCount {
    InstalledCount {
        plugins,
        user,
        project,
        local,
    }
}

// ---- Claude Code --------------------------------------------------------------

/// Every kind of source and layer Claude Code records.
fn claude_home() -> Home {
    let h = Home::new();
    let base = ".claude/plugins/marketplaces";
    // A clone, and one with the source's own `path`.
    let official = h.json(
        &format!("{base}/claude-plugins-official/.claude-plugin/marketplace.json"),
        &manifest("claude-plugins-official", &["a", "b"]),
    );
    touch(&official, BASE - 100);
    h.json(
        &format!("{base}/sub/catalog/marketplace.json"),
        &manifest("sub", &["s"]),
    );
    // A downloaded `marketplace.json` (the `url` kind: a file).
    let url_file = h.json(&format!("{base}/from-url"), &manifest("from-url", &["u"]));
    touch(&url_file, BASE - 50);
    // The person's folder and file.
    h.json(
        "my-folder/.claude-plugin/marketplace.json",
        &manifest("folder", &["f"]),
    );
    h.json("my-file/lists/m.json", &manifest("file", &["x", "y", "z"]));
    // A project's marketplace.
    h.json(
        &format!("{base}/proj/.claude-plugin/marketplace.json"),
        &manifest("proj", &["p"]),
    );

    let location = |n: &str| h.slash(&format!("{base}/{n}"));
    h.json(
        ".claude/plugins/known_marketplaces.json",
        &json!({
            "claude-plugins-official": {
                "source": {"source": "github", "repo": "anthropics/claude-plugins-official"},
                "installLocation": location("claude-plugins-official")
            },
            "sub": {
                "source": {"source": "git", "url": "https://u:p@example.com/o/r.git?t=1",
                           "ref": "v2", "path": "catalog/marketplace.json",
                           "sparsePaths": ["catalog", "plugins"]},
                "installLocation": location("sub"),
                "lastUpdated": "2027-01-01T00:00:00.000Z",
                "autoUpdate": true
            },
            "from-url": {
                "source": {"source": "url", "url": "https://example.com/m.json"},
                "installLocation": location("from-url")
            },
            "folder": {
                "source": {"source": "directory", "path": h.slash("my-folder")},
                "installLocation": h.slash("my-folder"),
                "lastUpdated": "2027-01-01T00:00:00.000Z"
            },
            "file": {
                "source": {"source": "file", "path": h.slash("my-file/lists/m.json")},
                "installLocation": h.slash("my-file/lists/m.json")
            },
            "proj": {
                "source": {"source": "github", "repo": "fake-owner/proj"},
                "installLocation": location("proj")
            },
            "npm-one": {
                "source": {"source": "npm", "package": "x"},
                "installLocation": location("npm-one")
            },
            "Tools": {
                "source": {"source": "github", "repo": "fake-owner/tools"},
                "installLocation": location("Tools")
            }
        }),
    );
    h.write(
        ".claude/settings.json",
        r#"{
  // comments are allowed here
  "extraKnownMarketplaces": {
    "sub": {"source": {"source": "git", "url": "https://example.com/o/r.git"}, "autoUpdate": false},
    "declared": {"source": {"source": "github", "repo": "fake-owner/declared"}},
    "tools": {"source": {"source": "github", "repo": "fake-owner/tools2"}},
  }
}"#,
    );
    h.json(
        ".claude/plugins/installed_plugins.json",
        &json!({"version": 2, "plugins": {
            "a@claude-plugins-official": [{"scope": "user"}],
            "b@Claude-Plugins-Official": [{"scope": "user"}, {"scope": "user"}],
            "p@proj": [{"scope": "project", "projectPath": "C:/x"}, {"scope": "local"}]
        }}),
    );
    h.json(
        ".claude/plugins/plugin-directory-marketplace.json",
        &json!({"enabled": false}),
    );
    h.json(
        ".claude/plugins/known_marketplaces_claudeai.json",
        &json!({}),
    );
    h
}

#[test]
fn claude_rows_say_each_kind_where_it_is() {
    use MarketplaceLayer as L;
    use MarketplaceState as S;
    let h = claude_home();
    let rows = h.rows(HarnessId::Claude);

    let o = row(&rows, "claude-plugins-official");
    assert_eq!(o.layer, L::KnownOnly);
    assert_eq!(o.state, S::Ok);
    assert!(o.default);
    assert_eq!(o.auto_update, Some(AutoUpdate::OfficialDefault));
    assert_eq!((o.plugins, o.installed), (Some(2), count(2, 3, 0, 0)));
    assert_eq!(o.owner.as_deref(), Some("claude-plugins-official owner"));
    assert_eq!(o.fetched_basis, Some(FetchedBasis::CopyTime));
    assert_eq!(o.fetched_at.as_deref(), Some("2027-01-15T07:58:20Z"));
    assert!(o.removable, "{o:?}");
    assert_eq!(o.facts.gone.len(), 1);

    let s = row(&rows, "sub");
    assert_eq!((s.layer, s.state), (L::User, S::Ok));
    assert_eq!(s.source.kind, MarketSourceKind::Git);
    assert_eq!(s.source.shown, "https://example.com/o/r.git?…");
    assert_eq!(s.source.git_ref.as_deref(), Some("v2"));
    assert_eq!(
        s.source.sub.as_deref(),
        Some("catalog/marketplace.json, catalog, plugins")
    );
    // The declaration's `autoUpdate` comes before the record's.
    assert_eq!(s.auto_update, None);
    assert_eq!(s.fetched_basis, Some(FetchedBasis::Recorded));
    assert_eq!(s.fetched_at.as_deref(), Some("2027-01-01T00:00:00.000Z"));
    // Relative plugin sources start at the clone.
    assert_eq!(
        s.facts.root.as_deref(),
        Some(h.p(".claude/plugins/marketplaces/sub").as_path())
    );

    let u = row(&rows, "from-url");
    assert_eq!((u.state, u.plugins), (S::Ok, Some(1)));
    assert_eq!(u.source.kind, MarketSourceKind::Url);
    assert_eq!(u.fetched_basis, Some(FetchedBasis::CopyTime));

    for (name, plugins) in [("folder", 1), ("file", 3)] {
        let f = row(&rows, name);
        assert_eq!((f.state, f.plugins), (S::Ok, Some(plugins)), "{name}");
        assert_eq!(f.fetched_basis, Some(FetchedBasis::InPlace), "{name}");
        assert_eq!(f.fetched_at, None, "{name}");
        assert!(f.facts.gone.is_empty(), "{name}");
    }
    assert_eq!(row(&rows, "folder").source.shown, "~/my-folder");

    let p = row(&rows, "proj");
    assert_eq!(p.installed, count(1, 0, 1, 1));
    assert!(!p.removable);
    assert!(reason(p).contains("プロジェクトかローカルの範囲"), "{p:?}");
    // The command moves into acm's empty folder, and runs nothing when the
    // move fails.
    assert_eq!(
        p.manual.as_deref(),
        Some(manage::words::manual::claude_remove("proj").as_str())
    );
    assert!(p.manual.as_deref().unwrap().contains("-ErrorAction Stop"));
    let caution = p.caution.as_ref().expect("a caution with the command");
    assert!(
        caution.ja().contains("そのプロジェクトの設定も消えます"),
        "{p:?}"
    );
    assert!(!said(p, "そのプロジェクトの設定も消えます"), "{p:?}");

    let n = row(&rows, "npm-one");
    assert_eq!((n.state, n.plugins), (S::Unsupported, None));
    assert!(said(n, "種類「npm」"));

    let d = row(&rows, "declared");
    assert_eq!((d.layer, d.state), (L::DeclaredOnly, S::NotFetched));
    assert!(!d.removable && d.manual.is_none());
    assert!(reason(d).contains("取得していないため"), "{d:?}");
    assert!(said(d, "まだ取得していません"), "{d:?}");
    let by_hand = d.by_hand.as_ref().expect("how to remove it by hand");
    assert!(
        by_hand.ja().contains("extraKnownMarketplaces.declared"),
        "{d:?}"
    );
    assert!(!said(d, "extraKnownMarketplaces.declared"), "{d:?}");

    // Names that differ in case only: neither is removed, ids differ.
    let (a, b) = (row(&rows, "Tools"), row(&rows, "tools"));
    for m in [a, b] {
        assert!(!m.removable, "{m:?}");
        assert!(reason(m).contains("大文字と小文字"), "{m:?}");
    }
    assert_ne!(a.id, b.id);
    assert_eq!(a.id, catalogs::row_id(HarnessId::Claude, "tools"));
    // A clone that is not there yet is fetched from GitHub.
    assert_eq!(a.state, S::NotFetched);

    let dir = row(&rows, catalogs::CLAUDE_DIRECTORY);
    assert_eq!((dir.layer, dir.state), (L::BuiltIn, S::Off));
    assert_eq!(dir.plugins, None);
    assert!(!dir.removable);
    assert_eq!(
        dir.manual.as_deref(),
        Some("claude plugin marketplace add anthropic-plugin-directory")
    );

    let all = catalogs::read(&h.paths, &SafeFs::new(&h.paths), HarnessId::Claude);
    assert!(all.notes.iter().any(|t| t.ja().contains("claude.ai")));
    let ids: std::collections::HashSet<_> = rows.iter().map(|m| m.id.clone()).collect();
    assert_eq!(ids.len(), rows.len());
}

#[test]
fn the_listing_fills_the_rows_and_points_listings_at_them() {
    let h = claude_home();
    let m = Mock::default();
    m.set(
        &raw("fake-owner/tools", ".claude-plugin/marketplace.json"),
        ok(manifest("Tools", &["t1", "t2"])),
    );
    let r = h.load(&m, t(0), false);
    let s = src(&r, SourceId::ClaudePlugins);
    let tools = row(&s.markets, "Tools");
    assert_eq!(
        (tools.state, tools.plugins, tools.fetched_basis),
        (MarketplaceState::Ok, Some(2), Some(FetchedBasis::Network))
    );
    assert_eq!(tools.owner.as_deref(), Some("Tools owner"));
    let t1 = r.items.iter().find(|i| i.name == "t1").unwrap();
    assert_eq!(t1.marketplace_id.as_deref(), Some(tools.id.as_str()));
    let f = r.items.iter().find(|i| i.name == "f").unwrap();
    assert_eq!(
        f.marketplace_id.as_deref(),
        Some(row(&s.markets, "folder").id.as_str())
    );
    // Declared only: nothing is fetched for it.
    assert!(!m.raw_log().iter().any(|u| u.contains("declared")));
    let json = serde_json::to_value(&r).unwrap();
    assert!(!json.to_string().contains("u:p@"), "{json}");

    // A day later the network is down: the copy of the fetched one.
    m.set(
        &raw("fake-owner/tools", ".claude-plugin/marketplace.json"),
        Err(FetchError::Network),
    );
    let r = h.load(&m, t(25 * 3600), false);
    let tools = row(&src(&r, SourceId::ClaudePlugins).markets, "Tools");
    assert_eq!(
        (tools.state, tools.fetched_basis),
        (MarketplaceState::Stale, Some(FetchedBasis::Cache))
    );
    assert!(said(tools, "前回の取得分"));
}

/// What the marketplaces' screen needs besides the rows: the harness's own
/// notes apart from the rows' messages, whether it was found, its CLI; and
/// an addition is offered again only for a record one input can say.
#[test]
fn the_source_says_the_harness_and_the_rows_what_can_be_added_again() {
    let h = claude_home();
    let r = h.load(&Mock::default(), t(0), false);
    let s = src(&r, SourceId::ClaudePlugins);
    assert!(s.notes.iter().any(|n| n.ja().contains("claude.ai")));
    assert!(s.messages.iter().any(|n| n.ja().contains("claude.ai")));
    assert_eq!(s.detected, Some(true));
    // No `claude` on this fake home's PATH: nothing to resolve.
    assert_eq!(s.cli, None);
    let other = src(&r, SourceId::McpRegistry);
    assert_eq!((other.detected, other.cli.as_ref()), (None, None));

    let readd = |name: &str| {
        row(&s.markets, name)
            .facts
            .readd
            .as_ref()
            .map(|a| a.source().to_string())
    };
    assert_eq!(
        readd("claude-plugins-official").as_deref(),
        Some("anthropics/claude-plugins-official")
    );
    assert!(readd("folder").is_some());
    // A place inside the repository and a masked-away URL cannot be said.
    assert_eq!(readd("sub"), None);
    assert_eq!(readd("npm-one"), None);
}

#[test]
fn a_cli_that_is_not_there_takes_the_removal_away() {
    let h = claude_home();
    let mut rows = h.rows(HarnessId::Claude);
    catalogs::apply_cli_state(rows.iter_mut(), HarnessId::Claude, CliState::Missing);
    let o = row(&rows, "claude-plugins-official");
    assert!(!o.removable);
    assert!(reason(o).contains("claude の CLI が見つからない"), "{o:?}");
    // A row refused for another reason keeps it.
    assert!(reason(row(&rows, "proj")).contains("プロジェクトかローカル"));

    let mut rows = h.rows(HarnessId::Claude);
    catalogs::apply_cli_state(
        rows.iter_mut(),
        HarnessId::Claude,
        CliState::Moved("CLAUDE_CONFIG_DIR"),
    );
    assert!(reason(row(&rows, "claude-plugins-official")).contains("CLAUDE_CONFIG_DIR"));
}

// ---- a 404 from GitHub --------------------------------------------------------

#[test]
fn a_missing_repository_is_asked_for_once_a_day() {
    let h = Home::new();
    h.json(
        ".copilot/settings.json",
        &json!({"extraKnownMarketplaces": {
            "gone": {"source": {"source": "github", "repo": "fake-owner/gone"}},
            "forbidden": {"source": {"source": "github", "repo": "fake-owner/forbidden"}},
            "limited": {"source": {"source": "github", "repo": "fake-owner/limited"}}
        }}),
    );
    let m = Mock::default();
    m.set(
        &raw("fake-owner/forbidden", "marketplace.json"),
        Err(FetchError::Status(403)),
    );
    m.set(
        &raw("fake-owner/limited", "marketplace.json"),
        Err(FetchError::rate_limited(429)),
    );
    let r = h.load(&m, t(0), false);
    let s = src(&r, SourceId::CopilotPlugins);
    for (name, state) in [
        ("gone", MarketplaceState::Inaccessible),
        ("forbidden", MarketplaceState::Inaccessible),
        ("limited", MarketplaceState::NotFetched),
    ] {
        assert_eq!(row(&s.markets, name).state, state, "{name}");
    }
    assert!(said(row(&s.markets, "gone"), "サインインしていれば"));
    assert!(
        s.messages
            .iter()
            .any(|t| t.ja() == "gone: 見つかりませんでした(HTTP 404)"),
        "{:?}",
        s.messages
    );
    let gone = |log: &[String]| log.iter().filter(|u| u.contains("/gone/")).count();
    // The four places, in Copilot's order.
    let log = m.raw_log();
    assert_eq!(gone(&log), 4);
    assert!(log.contains(&raw("fake-owner/gone", ".plugin/marketplace.json")));

    // Within 24 hours the 404s are not asked for again.
    let r = h.load(&m, t(3600), false);
    assert_eq!(gone(&m.raw_log()), 0);
    assert_eq!(
        row(&src(&r, SourceId::CopilotPlugins).markets, "gone").state,
        MarketplaceState::Inaccessible
    );
    // A manual refresh asks; so does the next day.
    h.load(&m, t(3700), true);
    assert_eq!(gone(&m.raw_log()), 4);
    h.load(&m, t(3700 + 25 * 3600), false);
    assert_eq!(gone(&m.raw_log()), 4);

    // Published since: the refresh shows it.
    m.set(
        &raw("fake-owner/gone", "marketplace.json"),
        ok(manifest("gone", &["g"])),
    );
    let r = h.load(&m, t(3700 + 26 * 3600), true);
    let s = src(&r, SourceId::CopilotPlugins);
    assert_eq!(row(&s.markets, "gone").state, MarketplaceState::Ok);
    m.raw_log();
    h.load(&m, t(3700 + 27 * 3600), false);
    assert_eq!(gone(&m.raw_log()), 0);
}

// ---- Copilot --------------------------------------------------------------------

fn copilot_home() -> Home {
    let h = Home::new();
    let cache = "AppData/Local/copilot/marketplaces";
    let default_copy = format!("{cache}/_pinned/github-awesome-copilot-abc");
    h.json(
        &format!("{default_copy}/.github/plugin/marketplace.json"),
        &manifest("awesome-copilot", &["helper"]),
    );
    let team = h.json(
        &format!("{cache}/github-o-team/marketplace.json"),
        &manifest("team", &["t"]),
    );
    touch(&team, BASE - 100);
    h.json(
        &format!("{cache}/url+old-1/.claude-plugin/marketplace.json"),
        &manifest("old", &["o"]),
    );
    h.json(
        &format!("{cache}/freshness.json"),
        &json!({
            h.p(&default_copy).to_string_lossy(): (BASE - 3600) * 1000,
            "C:/elsewhere": 5000
        }),
    );
    h.json(
        "folder-market/.plugin/marketplace.json",
        &manifest("local", &["l1", "l2"]),
    );
    h.write(
        ".copilot/settings.json",
        &format!(
            r#"{{
  // Copilot writes comments here
  "extraKnownMarketplaces": {{
    "awesome-copilot": {{"source": {{"source": "github", "repo": "fake/other"}}}},
    "team": {{"source": {{"source": "github", "repo": "o/team", "ref": "main"}}}},
    "local": {{"source": {{"source": "directory", "path": "{}"}}}},
    "npm-m": {{"source": {{"source": "npm", "package": "x"}}}},
    "odd": {{"source": {{"source": "svn"}}}},
    "no-source": {{}},
  }},
  "enabledPlugins": {{"l1@local": true, "l2@local": false, "t@team": true}}
}}"#,
            h.slash("folder-market")
        ),
    );
    h.json(
        ".copilot/installed-plugins/old/o/plugin.json",
        &json!({"name": "o"}),
    );
    h
}

#[test]
fn copilot_rows_say_the_default_the_settings_and_the_copies() {
    use MarketplaceLayer as L;
    use MarketplaceState as S;
    let h = copilot_home();
    let rows = h.rows(HarnessId::Copilot);
    assert_eq!(
        names(&rows),
        ["awesome-copilot", "team", "local", "npm-m", "odd", "old"]
    );

    let d = row(&rows, "awesome-copilot");
    assert_eq!((d.layer, d.state, d.plugins), (L::Default, S::Ok, Some(1)));
    assert!(d.default && !d.removable);
    assert_eq!(reason(d), "Copilot の既定の marketplace は削除できません");
    assert_eq!(d.source.shown, "github/awesome-copilot");
    assert_eq!(d.fetched_basis, Some(FetchedBasis::Recorded));
    assert_eq!(d.fetched_at.as_deref(), Some("2027-01-15T07:00:00Z"));

    let team = row(&rows, "team");
    assert_eq!((team.layer, team.state), (L::User, S::Ok));
    assert_eq!(team.fetched_basis, Some(FetchedBasis::CopyTime));
    assert_eq!(team.source.git_ref.as_deref(), Some("main"));
    assert!(team.removable);
    // `enabledPlugins` alone is no installation of a GitHub marketplace.
    assert_eq!(team.installed, count(0, 0, 0, 0));

    let local = row(&rows, "local");
    assert_eq!((local.state, local.plugins), (S::Ok, Some(2)));
    assert_eq!(local.fetched_basis, Some(FetchedBasis::InPlace));
    assert_eq!(local.installed, count(1, 1, 0, 0));

    let npm = row(&rows, "npm-m");
    assert_eq!(npm.state, S::Unsupported);
    assert!(!npm.removable);
    assert!(said(npm, "すべて読みません"));
    let odd = row(&rows, "odd");
    assert!(said(odd, "acm は確かめていません") && !said(odd, "すべて"));

    let old = row(&rows, "old");
    assert_eq!((old.layer, old.state), (L::CopyOnly, S::Ok));
    assert!(!old.removable);
    assert!(reason(old).contains("config.json を読みません"), "{old:?}");
    assert_eq!(old.installed, count(1, 1, 0, 0));

    // The copies' listings stay in the listing.
    let m = Mock::default();
    let r = h.load(&m, t(0), false);
    for name in ["helper", "t", "o", "l2"] {
        assert!(
            r.items
                .iter()
                .any(|i| i.source == SourceId::CopilotPlugins && i.name == name),
            "{name}"
        );
    }
    assert!(m.raw_log().is_empty());
}

#[test]
fn copilot_s_own_list_is_laid_over_the_rows() {
    use MarketplaceLayer as L;
    let h = copilot_home();
    h.json(
        ".claude/plugins/known_marketplaces.json",
        &json!({"From-Claude": {}}),
    );
    let fs_ = SafeFs::new(&h.paths);
    let guard = CopilotGuard::read(&h.paths, &fs_);
    let listed = |name: &str, source: &str, is_default: bool| CopilotListed {
        name: name.into(),
        source: source.into(),
        is_default,
    };
    let rows = catalogs::overlay_copilot(
        h.rows(HarnessId::Copilot),
        &[
            listed("awesome-copilot", "GitHub: github/awesome-copilot", true),
            listed("team", "GitHub: o/team", false),
            listed("old", "URL: https://example.com/old", false),
            listed("org", "GitHub: org/market", false),
            listed("from-claude", "Local: ~/x", false),
        ],
        &guard,
    );
    let team = row(&rows, "team");
    assert_eq!((team.layer, team.cli_listed), (L::User, Some(true)));
    let local = row(&rows, "local");
    assert_eq!(local.cli_listed, Some(false));
    assert!(said(local, "Copilot の一覧に出ません"));

    // A copy the list names: a registration, with a plugin from it.
    let old = row(&rows, "old");
    assert_eq!(old.layer, L::CliOnly);
    assert!(said(old, "古い登録(config.json)"));
    assert!(!old.removable);
    assert!(reason(old).contains("入れたプラグインがある"), "{old:?}");
    assert_eq!(
        old.manual.as_deref(),
        Some("copilot plugin marketplace remove old")
    );

    let org = row(&rows, "org");
    assert_eq!((org.layer, org.cli_listed), (L::CliOnly, Some(true)));
    assert!(org.removable, "{org:?}");
    assert_eq!(org.source.kind, MarketSourceKind::Github);
    assert_eq!(org.source.shown, "org/market");
    assert_eq!(org.id, catalogs::row_id(HarnessId::Copilot, "org"));

    let c = row(&rows, "from-claude");
    assert!(!c.removable);
    assert!(reason(c).contains("Claude Code に同じ名前"), "{c:?}");
}

// ---- Codex ----------------------------------------------------------------------

fn codex_home() -> Home {
    let h = Home::new();
    let entry = |name: &str, source: Value| json!({"name": name, "source": source});
    // Four places of a manifest.
    h.json(
        "agents-mk/.agents/plugins/marketplace.json",
        &json!({"name": "agents-mk", "plugins": [
            entry("plain", json!("./plugins/plain")),
            {"name": "bare", "source": "plugins/bare", "description": "From the entry"}
        ]}),
    );
    h.json(
        "agents-mk/plugins/plain/.claude-plugin/plugin.json",
        &json!({"name": "plain", "description": "From the manifest", "version": "3.0.0"}),
    );
    h.json(
        "agents-mk/plugins/bare/.codex-plugin/plugin.json",
        &json!({"description": "NOT READ: no ./"}),
    );
    h.json(
        "api-mk/.agents/plugins/api_marketplace.json",
        &manifest("api-mk", &["api"]),
    );
    h.json(
        "claude-mk/.claude-plugin/marketplace.json",
        &manifest("claude-mk", &["c"]),
    );
    h.json(
        "cursor-mk/.cursor-plugin/marketplace.json",
        &json!({"name": "cursor-mk", "plugins": [entry("cur", json!("plugins/cur"))]}),
    );
    h.json(
        "cursor-mk/plugins/cur/.cursor-plugin/plugin.json",
        &json!({"description": "Cursor manifest"}),
    );
    // A git clone and the curated copy.
    let clone = ".codex/.tmp/marketplaces/cloned";
    h.json(
        &format!("{clone}/.agents/plugins/marketplace.json"),
        &manifest("cloned", &["g"]),
    );
    let record = h.write(&format!("{clone}/.codex-marketplace-install.json"), "{}");
    touch(&record, BASE - 10);
    h.json(
        ".codex/.tmp/plugins/.agents/plugins/marketplace.json",
        &manifest("openai-curated", &["cur1", "cur2"]),
    );
    // The personal one.
    h.json(
        ".agents/plugins/marketplace.json",
        &manifest("mine", &["me"]),
    );
    let local = |name: &str| {
        format!(
            "[marketplaces.{name}]\nsource_type = \"local\"\nsource = '{}'\n\n",
            h.slash(name)
        )
    };
    let mut config = String::new();
    for name in ["agents-mk", "api-mk", "claude-mk", "cursor-mk"] {
        config += &local(name);
    }
    config += "[marketplaces.cloned]\nsource_type = \"git\"\nsource = \"https://github.com/o/cloned.git\"\nref = \"main\"\nsparse_paths = [\"plugins\"]\n\n";
    config +=
        "[marketplaces.later]\nsource_type = \"git\"\nsource = \"https://example.com/later\"\n\n";
    config += "[marketplaces.\"a.b\"]\nsource_type = \"local\"\nsource = 'C:/nowhere'\n\n";
    config += "[plugins.\"cur1@openai-curated\"]\nenabled = true\n";
    h.write(".codex/config.toml", &config);
    h.json(
        ".codex/plugins/cache/openai-curated/cur2/1.0.0/.codex-plugin/plugin.json",
        &json!({"name": "cur2"}),
    );
    h
}

#[test]
fn codex_rows_say_the_registrations_the_default_and_the_personal_one() {
    use MarketplaceLayer as L;
    use MarketplaceState as S;
    let h = codex_home();
    let rows = h.rows(HarnessId::Codex);

    let curated = row(&rows, "openai-curated");
    assert_eq!((curated.layer, curated.state), (L::Default, S::Ok));
    assert!(curated.default && !curated.removable);
    assert!(reason(curated).contains("Codex が自分で同期する"));
    assert_eq!(curated.installed, count(2, 2, 0, 0));

    for name in ["agents-mk", "api-mk", "claude-mk", "cursor-mk"] {
        let m = row(&rows, name);
        assert_eq!((m.layer, m.state), (L::User, S::Ok), "{name}");
        assert_eq!(m.fetched_basis, Some(FetchedBasis::InPlace), "{name}");
        assert!(m.removable, "{name}");
    }
    assert_eq!(
        row(&rows, "claude-mk").owner.as_deref(),
        Some("claude-mk owner")
    );

    let cloned = row(&rows, "cloned");
    assert_eq!((cloned.state, cloned.plugins), (S::Ok, Some(1)));
    assert_eq!(cloned.source.kind, MarketSourceKind::Github);
    assert_eq!(cloned.source.shown, "o/cloned");
    assert_eq!(cloned.source.sub.as_deref(), Some("plugins"));
    assert_eq!(cloned.fetched_basis, Some(FetchedBasis::CopyTime));
    assert_eq!(cloned.fetched_at.as_deref(), Some("2027-01-15T07:59:50Z"));
    assert_eq!(cloned.facts.gone.len(), 1);

    let later = row(&rows, "later");
    assert_eq!(later.state, S::NotFetched);
    assert!(said(later, "手元に写しがありません"));

    let dotted = row(&rows, "a.b");
    assert!(!dotted.removable);
    assert_eq!(dotted.state, S::Missing);

    let mine = row(&rows, "mine");
    assert_eq!((mine.layer, mine.state), (L::Personal, S::Ok));
    assert!(!mine.removable);
    assert!(reason(mine).contains("config.toml に登録されていない"));
    assert_eq!(mine.source.shown, "~");

    let m = Mock::default();
    let r = h.load(&m, t(0), false);
    assert_eq!(src(&r, SourceId::CodexPlugins).state, SourceState::Partial);
    let item = |n: &str| {
        r.items
            .iter()
            .find(|i| i.source == SourceId::CodexPlugins && i.name == n)
            .unwrap_or_else(|| panic!("{n}"))
    };
    assert_eq!(item("plain").description, "From the manifest");
    assert_eq!(item("plain").version.as_deref(), Some("3.0.0"));
    // A path without `./` is not a folder here: the entry's own words.
    assert_eq!(item("bare").description, "From the entry");
    assert_eq!(item("cur").description, "Cursor manifest");
    for n in ["api", "c", "g", "cur1", "me"] {
        item(n);
    }
}

/// `read` reads files only: it takes no fetcher, and an unfetched copy is
/// only what the listing would fetch.
#[test]
fn reading_the_rows_uses_no_network() {
    let h = Home::new();
    let all = catalogs::read(&h.paths, &SafeFs::new(&h.paths), HarnessId::Copilot);
    assert_eq!(all.rows.len(), 1);
    let fetch = all.rows[0].fetch.as_ref().unwrap();
    assert_eq!(fetch.repo, "github/awesome-copilot");
    assert_eq!(fetch.candidates, acm_core::update::plugins::COPILOT_FILES);
    assert!(!h.paths.cache_dir().exists());
    for harness in [HarnessId::Claude, HarnessId::Codex] {
        assert!(h.rows(harness).is_empty(), "{harness:?}");
    }
}

// ---- links inside a copy ----------------------------------------------------------

/// A copy a harness keeps holds whatever the repository holds: a manifest
/// reached through a link below it is not read.
#[test]
fn nothing_in_a_copy_is_read_through_a_link() {
    let h = Home::new();
    // Outside every copy: what a link would lead to.
    h.json(
        "outside/marketplace.json",
        &manifest("outside", &["LEAKED"]),
    );
    h.json(
        "outside/plugin.json",
        &json!({"description": "LEAKED-DESCRIPTION"}),
    );
    let junction = |rel: &str| {
        let link = h.p(rel);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        junction::create(h.p("outside"), &link).unwrap();
    };

    // Claude Code: a clone whose `.claude-plugin` is a junction.
    junction(".claude/plugins/marketplaces/trap/.claude-plugin");
    h.json(
        ".claude/plugins/known_marketplaces.json",
        &json!({"trap": {
            "source": {"source": "github", "repo": "fake-owner/trap"},
            "installLocation": h.slash(".claude/plugins/marketplaces/trap")
        }}),
    );
    // Copilot: a cached copy whose `.plugin` is a junction.
    junction("AppData/Local/copilot/marketplaces/trap/.plugin");
    // Codex: a clone with a plugin folder that is a junction.
    let clone = ".codex/.tmp/marketplaces/cx";
    h.json(
        &format!("{clone}/.agents/plugins/marketplace.json"),
        &json!({"name": "cx", "plugins": [{"name": "p", "source": "./plugins/p"}]}),
    );
    junction(&format!("{clone}/plugins/p/.codex-plugin"));
    h.write(
        ".codex/config.toml",
        "[marketplaces.cx]\nsource_type = \"git\"\nsource = \"https://github.com/o/cx\"\n",
    );

    let m = Mock::default();
    let r = h.load(&m, t(0), false);
    let out = serde_json::to_string(&r).unwrap();
    assert!(!out.contains("LEAKED"), "{out}");

    let claude = src(&r, SourceId::ClaudePlugins);
    let trap = row(&claude.markets, "trap");
    assert_eq!(trap.state, MarketplaceState::Invalid);
    assert!(said(trap, "リンクを通るため"), "{trap:?}");
    // Not fetched in its place either.
    assert!(!m.raw_log().iter().any(|u| u.contains("fake-owner/trap")));
    let copilot = src(&r, SourceId::CopilotPlugins);
    assert!(
        copilot
            .messages
            .iter()
            .any(|t| t.ja().contains("リンクを通るため")),
        "{:?}",
        copilot.messages
    );
    // The Codex plugin is listed without its manifest.
    let p = r.items.iter().find(|i| i.name == "p").unwrap();
    assert_eq!(p.description, "");
}
