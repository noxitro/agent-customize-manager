//! The update check of plugins (P5, `update::plugins`): the installed
//! version against the harness's local copy of the marketplace, in a fake
//! home. No network and no CLI: the check has neither.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

use acm_core::model::{Asset, HarnessId, Kind, PluginFacts, UpdateState};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::scan;
use acm_core::update::plugins::{self, MarketCopy};
use acm_core::update::state::{Basis, Store};
use acm_core::update::{CheckCtx, CheckPart, GithubBase};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn write_json(path: &Path, v: &serde_json::Value) {
    write(path, &serde_json::to_string_pretty(v).unwrap());
}

/// Sets the time of change of `file`.
fn touch(file: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(file).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

struct Home {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
}

impl Home {
    fn h(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }
}

/// Installed Claude Code plugin `name@mkt` at `version` (user scope unless
/// a project is given).
fn claude_install(
    h: &Home,
    installed: &mut serde_json::Value,
    key: &str,
    version: &str,
    project: Option<&str>,
) {
    let (name, mkt) = key.split_once('@').unwrap();
    let path = h.h(&format!(".claude/plugins/cache/{mkt}/{name}/{version}"));
    write_json(
        &path.join(".claude-plugin/plugin.json"),
        &json!({"name": name, "description": format!("{name} plugin"), "version": version}),
    );
    let mut e = json!({
        "scope": project.map_or("user", |_| "project"),
        "installPath": path,
        "version": version,
        "installedAt": "2026-01-01T00:00:00.000Z",
        "lastUpdated": "2026-01-01T00:00:00.000Z",
        "gitCommitSha": "0123456789abcdef0123456789abcdef01234567"
    });
    if let Some(p) = project {
        e["projectPath"] = json!(h.h(p));
    }
    installed["plugins"][key] = json!([e]);
}

/// A fake home with plugins of Claude Code (a cloned marketplace and a
/// folder one) and Copilot (two copies of one marketplace in its cache).
fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let h = Home {
        paths: Paths::from_home(&home),
        home,
        _tmp: tmp,
    };

    // ---- Claude Code: the clone of `market` ----
    let copy = h.h(".claude/plugins/marketplaces/market");
    write_json(
        &copy.join(".claude-plugin/marketplace.json"),
        &json!({"name": "market", "plugins": [
            {"name": "demo", "source": "./plugins/demo", "version": "1.5.0"},
            {"name": "same", "source": "./plugins/same"},
            {"name": "entry-only", "source": "./plugins/entry-only", "version": "3.0.0"},
            {"name": "remote", "source": {"source": "github", "repo": "owner/remote"}, "version": "9.9.9"},
            {"name": "escape", "source": "../../outside", "version": "9.9.9"},
            {"name": "noversion", "source": "./plugins/noversion"},
            {"name": "proj", "source": "./plugins/proj", "version": "5.0.0"}
        ]}),
    );
    // The plugin's own manifest wins over the entry.
    write_json(
        &copy.join("plugins/demo/.claude-plugin/plugin.json"),
        &json!({"name": "demo", "version": "2.0.0"}),
    );
    write_json(
        &copy.join("plugins/same/.claude-plugin/plugin.json"),
        &json!({"name": "same", "version": "1.0.0"}),
    );
    write_json(
        &copy.join("plugins/noversion/.claude-plugin/plugin.json"),
        &json!({"name": "noversion"}),
    );
    write_json(
        &h.h("outside/.claude-plugin/plugin.json"),
        &json!({"name": "escape", "version": "6.6.6"}),
    );
    // ---- Claude Code: a folder marketplace (the folder itself) ----
    let folder = h.h("my-market");
    write_json(
        &folder.join(".claude-plugin/marketplace.json"),
        &json!({"name": "folder-mkt", "metadata": {"pluginRoot": "./plugins"},
                "plugins": [{"name": "local", "source": "local"}]}),
    );
    write_json(
        &folder.join("plugins/local/.claude-plugin/plugin.json"),
        &json!({"name": "local", "version": "1.1.0"}),
    );
    write_json(
        &h.paths.claude_known_marketplaces(),
        &json!({
            "market": {"source": {"source": "github", "repo": "owner/market"},
                       "installLocation": copy, "lastUpdated": "2026-11-20T10:00:00.000Z"},
            "folder-mkt": {"source": {"source": "directory", "path": folder},
                           "installLocation": folder},
            "gone": {"source": {"source": "github", "repo": "owner/gone"},
                     "installLocation": h.h(".claude/plugins/marketplaces/gone")},
            "share": {"source": {"source": "github", "repo": "owner/share"},
                      "installLocation": r"\\server\share\mk"}
        }),
    );
    let mut installed = json!({"version": 2, "plugins": {}});
    for (key, version) in [
        ("demo@market", "1.0.0"),
        ("same@market", "1.0.0"),
        ("entry-only@market", "1.0.0"),
        ("remote@market", "1.0.0"),
        ("escape@market", "1.0.0"),
        ("noversion@market", "1.0.0"),
        ("local@folder-mkt", "1.0.0"),
        ("lost@gone", "1.0.0"),
        ("far@share", "1.0.0"),
    ] {
        claude_install(&h, &mut installed, key, version, None);
    }
    claude_install(&h, &mut installed, "proj@market", "1.0.0", Some("proj-dir"));
    write_json(&h.paths.claude_installed_plugins(), &installed);
    write_json(&h.paths.claude_settings(), &json!({"enabledPlugins": {}}));

    // ---- Copilot ----
    for (name, version) in [("cplug", "0.1.0"), ("csame", "1.0.0"), ("centry", "1.0.0")] {
        write_json(
            &h.h(&format!(
                ".copilot/installed-plugins/awesome-copilot/{name}/plugin.json"
            )),
            &json!({"name": name, "description": format!("{name} plugin"), "version": version}),
        );
    }
    let cache = h.paths.copilot_marketplaces();
    let entries = json!([
        {"name": "cplug", "source": "plugins/cplug"},
        {"name": "csame", "source": "./plugins/csame"},
        {"name": "centry", "source": "plugins/centry", "version": "2.0.0"}
    ]);
    for (dir, cplug, at) in [
        ("github-awesome-copilot", "0.2.0", 1_700_000_000),
        ("_pinned/github-awesome-copilot", "0.3.0", 1_800_000_000),
    ] {
        let root = cache.join(dir);
        let file = root.join(".github/plugin/marketplace.json");
        write_json(
            &file,
            &json!({"name": "awesome-copilot", "plugins": entries}),
        );
        touch(&file, at);
        write_json(
            &root.join("plugins/cplug/.github/plugin/plugin.json"),
            &json!({"name": "cplug", "version": cplug}),
        );
        write_json(
            &root.join("plugins/csame/plugin.json"),
            &json!({"name": "csame", "version": "1.0.0"}),
        );
    }
    h
}

/// The plugins of `harness` as the scan lists them, with what the scan
/// knows about their installs (the facts a check reads).
fn plugins_of(h: &Home, harness: HarnessId) -> Vec<Asset> {
    let resp = scan::scan(&h.paths);
    let installed: serde_json::Value =
        serde_json::from_slice(&fs::read(h.paths.claude_installed_plugins()).unwrap()).unwrap();
    resp.assets
        .into_iter()
        .filter(|a| a.kind == Kind::Plugin && a.readers.iter().any(|r| r.harness == harness))
        .map(|mut a| {
            let acm_core::model::Origin::Plugin { key, .. } = &a.origin else {
                panic!("{a:?}");
            };
            let key = key.clone();
            let (version, sha) = match harness {
                HarnessId::Claude => {
                    let e = &installed["plugins"][&key][0];
                    (
                        e["version"].as_str().map(str::to_string),
                        e["gitCommitSha"].as_str().map(str::to_string),
                    )
                }
                _ => {
                    let (name, mkt) = key.split_once('@').unwrap();
                    let f = h.h(&format!(
                        ".copilot/installed-plugins/{mkt}/{name}/plugin.json"
                    ));
                    let v: serde_json::Value =
                        serde_json::from_slice(&fs::read(f).unwrap()).unwrap();
                    (v["version"].as_str().map(str::to_string), None)
                }
            };
            a.upd.plugin = Some(PluginFacts {
                harness,
                marketplace: key.rsplit_once('@').map(|(_, m)| m.to_string()),
                key,
                scope: a.scope,
                version,
                git_commit_sha: sha,
                install_path: None,
                from_directory: false,
            });
            a
        })
        .collect()
}

fn check(h: &Home, assets: &[Asset], cancelled: bool) -> Store {
    let cancel = AtomicBool::new(cancelled);
    let github = GithubBase::production();
    let ctx = CheckCtx {
        paths: &h.paths,
        github: &github,
        now: SystemTime::now(),
        cancel: &cancel,
    };
    let mut store = Store::default();
    let refs: Vec<&Asset> = assets.iter().collect();
    plugins::check(&ctx, &refs, &mut store, &mut CheckPart::default());
    store
}

fn find<'a>(assets: &'a [Asset], name: &str) -> &'a Asset {
    assets
        .iter()
        .find(|a| a.name == name)
        .unwrap_or_else(|| panic!("plugin {name}"))
}

/// What the check says about `name`: the version the copy offers and the
/// state laid over the list.
fn said(store: &Store, assets: &[Asset], name: &str) -> (Option<String>, UpdateState) {
    let a = find(assets, name);
    let rec = store
        .plugins
        .get(&a.id)
        .unwrap_or_else(|| panic!("no record of {name}"));
    let v = plugins::view(rec, a.upd.plugin.as_ref().unwrap()).unwrap();
    (rec.latest.clone(), v.state)
}

#[test]
fn claude_code_plugins_against_the_clone_of_their_marketplace() {
    let h = home();
    let assets = plugins_of(&h, HarnessId::Claude);
    let store = check(&h, &assets, false);
    let s = |name| said(&store, &assets, name);
    // A different version: "outdated", in the words of a different one.
    assert_eq!(s("demo"), (Some("2.0.0".into()), UpdateState::Available));
    let a = find(&assets, "demo");
    let v = plugins::view(&store.plugins[&a.id], a.upd.plugin.as_ref().unwrap()).unwrap();
    let note = v.note.unwrap();
    assert!(note.en().contains("different version"), "{}", note.en());
    assert!(note.ja().contains("違う版"), "{}", note.ja());
    assert!(!note.en().contains("newer"));
    // When the copy was brought up to date, as Claude Code records it.
    assert_eq!(v.copy_date.as_deref(), Some("2026-11-20T10:00:00.000Z"));
    let rec = &store.plugins[&a.id];
    assert_eq!(rec.basis, Basis::LocalCopy);
    assert_eq!(
        rec.installed.as_deref(),
        Some("1.0.0@0123456789abcdef0123456789abcdef01234567")
    );
    // The same version is not "up to date": the copy may be old.
    assert_eq!(s("same"), (Some("1.0.0".into()), UpdateState::Unchecked));
    // No manifest in the copy: the entry's version.
    assert_eq!(
        s("entry-only"),
        (Some("3.0.0".into()), UpdateState::Available)
    );
    // A folder marketplace is read where it is, `pluginRoot` included.
    assert_eq!(s("local"), (Some("1.1.0".into()), UpdateState::Available));
    // Nothing acm can tell: kept elsewhere, outside the copy, no version,
    // no copy, a copy on the network.
    for name in ["remote", "escape", "noversion", "lost", "far"] {
        assert_eq!(s(name), (None, UpdateState::Unchecked), "{name}");
        let a = find(&assets, name);
        let v = plugins::view(&store.plugins[&a.id], a.upd.plugin.as_ref().unwrap()).unwrap();
        assert!(v.note.unwrap().en().contains("cannot check it"), "{name}");
    }
    // A project's plugin is not compared.
    assert!(!store.plugins.contains_key(&find(&assets, "proj").id));
}

#[test]
fn copilot_plugins_against_the_newest_copy_in_its_cache() {
    let h = home();
    let assets = plugins_of(&h, HarnessId::Copilot);
    let store = check(&h, &assets, false);
    let s = |name| said(&store, &assets, name);
    // `_pinned` holds the newer copy.
    assert_eq!(s("cplug"), (Some("0.3.0".into()), UpdateState::Available));
    assert_eq!(s("csame"), (Some("1.0.0".into()), UpdateState::Unchecked));
    // Copilot reads the plugin's manifest only, not the entry.
    assert_eq!(s("centry"), (None, UpdateState::Unchecked));
    let rec = &store.plugins[&find(&assets, "cplug").id];
    assert_eq!(rec.copy_date.as_deref(), Some("2027-01-15T08:00:00Z"));
}

/// The one lookup of a copy: Claude Code's clone (or folder), Copilot's
/// newest copy of that name; none for the others.
#[test]
fn where_the_copy_of_a_marketplace_is() {
    let h = home();
    let fs_ = SafeFs::new(&h.paths);
    let c: MarketCopy =
        plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "market").unwrap();
    assert_eq!(c.root, h.h(".claude/plugins/marketplaces/market"));
    assert_eq!(c.name, "market");
    let c = plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "folder-mkt").unwrap();
    assert_eq!(c.root, h.h("my-market"));
    assert!(plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "gone").is_none());
    assert!(plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "share").is_none());
    assert!(plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "nope").is_none());
    let c =
        plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Copilot, "Awesome-Copilot").unwrap();
    assert!(
        c.root.ends_with("_pinned/github-awesome-copilot"),
        "{:?}",
        c.root
    );
    assert!(plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Codex, "market").is_none());
    // Copilot's copies, one per name.
    let (copies, notes) = plugins::copilot_copies(&h.paths, &|p: &Path| {
        plugins::read_json(&fs_, &acm_core::scan::util::Display::new(&h.home), p)
    });
    assert_eq!(copies.len(), 1);
    assert!(notes.is_empty());
}

/// A copy may be any repository the person added (stage M), so a link in
/// it may point anywhere: a plugin reached through one is not read, and the
/// check says nothing about it (P2-22).
#[test]
fn a_plugin_reached_through_a_link_in_its_copy_is_not_read() {
    let h = home();
    let copy = h.h(".claude/plugins/marketplaces/market");
    let outside = h.h("elsewhere");
    write_json(
        &outside.join(".claude-plugin/plugin.json"),
        &json!({"name": "demo", "version": "7.7.7"}),
    );
    // The plugin's folder is a link, then only the folder of its manifest.
    let plugin = copy.join("plugins/demo");
    fs::remove_dir_all(&plugin).unwrap();
    junction::create(&outside, &plugin).unwrap();
    let manifest_dir = copy.join("plugins/same/.claude-plugin");
    fs::remove_dir_all(&manifest_dir).unwrap();
    junction::create(outside.join(".claude-plugin"), &manifest_dir).unwrap();

    let fs_ = SafeFs::new(&h.paths);
    let display = acm_core::scan::util::Display::new(&h.home);
    let c = plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, "market").unwrap();
    for name in ["demo", "same"] {
        assert_eq!(
            plugins::offered_plugin(&fs_, &display, &c, HarnessId::Claude, name),
            None,
            "{name}"
        );
        assert_eq!(
            plugins::offered_version(&fs_, &display, &c, HarnessId::Claude, name),
            None,
            "{name}"
        );
    }
    // The others of the copy are still read.
    assert_eq!(
        plugins::offered_version(&fs_, &display, &c, HarnessId::Claude, "entry-only").as_deref(),
        Some("3.0.0")
    );
}

/// Claude Code keeps something else per kind of source: a downloaded
/// `marketplace.json`, the person's own file, or a clone read at the path
/// the source names. The check finds the same copy as the listing.
#[test]
fn claude_code_copies_by_the_kind_of_source() {
    let h = home();
    let manifest = |name: &str| json!({"name": name, "plugins": []});
    let down = h.h(".claude/plugins/marketplaces/from-url.json");
    write_json(&down, &manifest("from-url"));
    let one = h.h("single/.claude-plugin/marketplace.json");
    write_json(&one, &manifest("from-file"));
    let clone = h.h(".claude/plugins/marketplaces/with-path");
    write_json(&clone.join("catalog/sub/mk.json"), &manifest("with-path"));
    write_json(
        &h.paths.claude_known_marketplaces(),
        &json!({
            "from-url": {"source": {"source": "url", "url": "https://example.com/m.json"},
                         "installLocation": down},
            "from-file": {"source": {"source": "file", "path": one},
                          "installLocation": one},
            "with-path": {"source": {"source": "github", "repo": "owner/with-path",
                                     "path": "catalog/sub/mk.json"},
                          "installLocation": clone,
                          "lastUpdated": "2026-11-21T10:00:00.000Z"}
        }),
    );
    let fs_ = SafeFs::new(&h.paths);
    let find = |name| plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Claude, name).unwrap();
    let c = find("from-url");
    assert_eq!((&c.root, &c.file), (&down, &down));
    let c = find("from-file");
    assert_eq!((&c.root, &c.file), (&h.h("single"), &one));
    let c = find("with-path");
    assert_eq!(c.root, clone.join("catalog"));
    assert_eq!(c.file, clone.join("catalog/sub/mk.json"));
    assert_eq!(c.date.as_deref(), Some("2026-11-21T10:00:00.000Z"));
}

/// Copilot looks for `marketplace.json` in four places, and its own record
/// of when it fetched a copy is the copy's date.
#[test]
fn every_place_copilot_keeps_a_manifest_in() {
    let h = home();
    let cache = h.paths.copilot_marketplaces();
    for (dir, rel) in [
        ("at-root", "marketplace.json"),
        ("in-plugin", ".plugin/marketplace.json"),
        ("in-claude", ".claude-plugin/marketplace.json"),
    ] {
        let file = cache.join(dir).join(rel);
        write_json(&file, &json!({"name": dir, "plugins": []}));
        touch(&file, 1_700_000_000);
    }
    // The first of the places counts.
    write_json(
        &cache.join("at-root/.plugin/marketplace.json"),
        &json!({"name": "shadowed", "plugins": []}),
    );
    let key = cache.join("at-root").to_string_lossy().into_owned();
    write_json(
        &h.paths.copilot_freshness(),
        &json!({key: 1_800_000_000_000_u64}),
    );
    let fs_ = SafeFs::new(&h.paths);
    let find = |name| plugins::marketplace_copy(&h.paths, &fs_, HarnessId::Copilot, name);
    let c = find("at-root").unwrap();
    assert_eq!(c.file, cache.join("at-root").join("marketplace.json"));
    assert_eq!(c.date.as_deref(), Some("2027-01-15T08:00:00Z"));
    for (name, rel) in [
        ("in-plugin", ".plugin/marketplace.json"),
        ("in-claude", ".claude-plugin/marketplace.json"),
    ] {
        let c = find(name).unwrap();
        assert_eq!(c.file, cache.join(name).join(rel));
        assert_eq!(c.date.as_deref(), Some("2023-11-14T22:13:20Z"), "{name}");
    }
    assert!(find("shadowed").is_none());
}

/// A record stands only for the version installed when it was made.
#[test]
fn a_record_is_dropped_once_the_plugin_changes() {
    let h = home();
    let mut assets = plugins_of(&h, HarnessId::Claude);
    let store = check(&h, &assets, false);
    let a = assets.iter_mut().find(|a| a.name == "demo").unwrap();
    let rec = &store.plugins[&a.id];
    let f = a.upd.plugin.as_mut().unwrap();
    assert!(plugins::view(rec, f).is_some());
    f.version = Some("2.0.0".into());
    assert_eq!(plugins::view(rec, f), None);
    f.version = Some("1.0.0".into());
    f.git_commit_sha = Some("f".repeat(40));
    assert_eq!(plugins::view(rec, f), None);
}

/// A broken `known_marketplaces.json` leaves every Claude Code plugin
/// without a version to compare; a stopped check records nothing.
#[test]
fn broken_files_and_a_stopped_check() {
    let h = home();
    let assets = plugins_of(&h, HarnessId::Claude);
    assert!(check(&h, &assets, true).plugins.is_empty());
    write(&h.paths.claude_known_marketplaces(), "{broken");
    let store = check(&h, &assets, false);
    assert!(!store.plugins.is_empty());
    assert!(
        store
            .plugins
            .values()
            .all(|r| r.latest.is_none() && r.copy_date.is_none())
    );
}

#[test]
fn what_a_check_says_before_it_runs() {
    assert_eq!(
        acm_core::text::update::network::local_copy().en(),
        "acm compares it with the local copy of the marketplace (no network)"
    );
}
