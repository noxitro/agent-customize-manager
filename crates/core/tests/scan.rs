//! Scan tests against a fake HOME built at test time.

mod fixture;

use std::fs;
use std::path::Path;

use acm_core::model::{Asset, AssetsResponse, HarnessId, Kind, Scope, Via};
use acm_core::paths::Paths;
use acm_core::scan;
use serde_json::Value;

fn find<'a>(r: &'a AssetsResponse, kind: Kind, name: &str) -> &'a Asset {
    r.assets
        .iter()
        .find(|a| a.kind == kind && a.name == name)
        .unwrap_or_else(|| panic!("{kind:?} {name} missing"))
}

fn readers(a: &Asset) -> Vec<(HarnessId, Via)> {
    a.readers.iter().map(|r| (r.harness, r.via)).collect()
}

fn errors(r: &AssetsResponse, h: HarnessId) -> &[String] {
    &r.harnesses[h.index()].errors
}

#[test]
fn harness_detection() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let det: Vec<(HarnessId, bool)> = r.harnesses.iter().map(|h| (h.id, h.detected)).collect();
    assert_eq!(
        det,
        [
            (HarnessId::Claude, true),
            (HarnessId::Copilot, true),
            (HarnessId::Opencode, true),
            (HarnessId::Codex, true),
            (HarnessId::Strata, false),
        ]
    );
    let names: Vec<&str> = r.harnesses.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        ["Claude Code", "Copilot", "OpenCode", "Codex", "Strata"]
    );

    // Strata via $DSH_HOME.
    fs::create_dir_all(fx.home.join("dsh-elsewhere")).unwrap();
    let p = fx
        .paths
        .clone()
        .with_dsh_home(fx.home.join("dsh-elsewhere"));
    let r = scan::scan(&p);
    assert!(r.harnesses[HarnessId::Strata.index()].detected);
    // Strata now reads the shared folder too.
    let a = find(&r, Kind::Skill, "shared-only");
    assert!(readers(a).contains(&(HarnessId::Strata, Via::Shared)));
}

#[test]
fn skills_are_merged_by_real_path() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);

    let linked = find(&r, Kind::Skill, "linked-skill");
    assert_eq!(
        readers(linked),
        [
            (HarnessId::Claude, Via::Link),
            (HarnessId::Copilot, Via::Link),
            (HarnessId::Opencode, Via::Shared),
            (HarnessId::Codex, Via::Shared),
        ]
    );
    assert!(linked.shared_real_path);
    assert_eq!(
        linked.path.as_deref(),
        Some("~/.agents/skills/linked-skill")
    );
    assert_eq!(linked.source.label, "owner/repo");
    assert_eq!(
        serde_json::to_value(linked.update).unwrap(),
        Value::from("unchecked")
    );
    assert_eq!(
        linked.updated_at.as_deref(),
        Some("2026-02-03T04:05:06.000Z")
    );
    assert_eq!(
        r.assets.iter().filter(|a| a.name == "linked-skill").count(),
        1,
        "one asset for one real path"
    );

    let real = find(&r, Kind::Skill, "real-skill");
    assert_eq!(
        readers(real),
        [
            (HarnessId::Claude, Via::Direct),
            (HarnessId::Copilot, Via::Shared)
        ]
    );
    assert_eq!(real.enabled, Some(true), "name-only is not off");
    assert_eq!(real.updated_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(
        serde_json::to_value(real.update).unwrap(),
        Value::from("unknown")
    );

    let shared = find(&r, Kind::Skill, "shared-only");
    assert_eq!(
        readers(shared),
        [
            (HarnessId::Copilot, Via::Shared),
            (HarnessId::Opencode, Via::Shared),
            (HarnessId::Codex, Via::Shared),
        ]
    );

    let cop = find(&r, Kind::Skill, "cop-only");
    assert_eq!(readers(cop), [(HarnessId::Copilot, Via::Direct)]);
    assert!(!cop.shared_real_path);

    assert!(!r.assets.iter().any(|a| a.name == "not-a-skill"));
    assert!(
        errors(&r, HarnessId::Claude)
            .iter()
            .any(|e| e.contains("~/.claude/skills/broken-link") && e.contains("リンク先")),
        "{:?}",
        errors(&r, HarnessId::Claude)
    );
}

#[test]
fn enabled_states() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let off = find(&r, Kind::Skill, "off-skill");
    assert_eq!(off.enabled, Some(false));
    let partly = find(&r, Kind::Skill, "claude-off");
    assert_eq!(partly.enabled, Some(true));
    assert!(
        partly
            .warnings
            .iter()
            .any(|w| w.contains("Claude Code では無効"))
    );
    // Copilot disables the shared skill only for itself.
    assert_eq!(find(&r, Kind::Plugin, "demo").enabled, Some(true));
    assert_eq!(find(&r, Kind::Plugin, "nodesc").enabled, None);
    assert_eq!(find(&r, Kind::Plugin, "cplug").enabled, Some(false));
    assert_eq!(find(&r, Kind::Plugin, "dplug").enabled, None);
    assert_eq!(find(&r, Kind::Mcp, "local-off").enabled, Some(false));
    assert_eq!(find(&r, Kind::Mcp, "rejected").enabled, Some(false));
    // `.mcp.json`: approved in ~/.claude.json or ~/.claude/settings.json → on;
    // rejected → off; no record (pending approval) → unknown.
    assert_eq!(find(&r, Kind::Mcp, "proj-sse").enabled, Some(true));
    assert_eq!(find(&r, Kind::Mcp, "settings-approved").enabled, Some(true));
    assert_eq!(find(&r, Kind::Mcp, "pending").enabled, None);
}

#[test]
fn approve_all_project_servers_setting() {
    let fx = fixture::build();
    fixture::write(
        &fx.home.join(".claude/settings.json"),
        r#"{"enableAllProjectMcpServers":true,"disabledMcpjsonServers":["proj-sse"]}"#,
    );
    let r = scan::scan(&fx.paths);
    assert_eq!(find(&r, Kind::Mcp, "pending").enabled, Some(true));
    // A rejection wins over the blanket approval.
    assert_eq!(find(&r, Kind::Mcp, "proj-sse").enabled, Some(false));
    assert_eq!(find(&r, Kind::Mcp, "rejected").enabled, Some(false));
}

#[test]
fn non_object_server_maps_are_errors() {
    let fx = fixture::build();
    fixture::write(
        &fx.home.join(".copilot/mcp-config.json"),
        r#"{"mcpServers":[]}"#,
    );
    fixture::write(
        &fx.home.join("AppData/Roaming/Code/User/mcp.json"),
        r#"{"servers":"nope"}"#,
    );
    fixture::write(
        &fx.home.join("proj/.mcp.json"),
        r#"{"mcpServers":{"ok":{"command":"node"},"bad":"SECRET-string"}}"#,
    );
    let r = scan::scan(&fx.paths);
    let cop = errors(&r, HarnessId::Copilot);
    assert!(
        cop.contains(
            &"~/.copilot/mcp-config.json の mcpServers を読めませんでした(形式が想定と違います)"
                .to_string()
        ),
        "{cop:?}"
    );
    assert!(cop.contains(
        &"~/AppData/Roaming/Code/User/mcp.json の servers を読めませんでした(形式が想定と違います)"
            .to_string()
    ));
    assert!(
        !r.assets
            .iter()
            .any(|a| a.name == "cop-srv" || a.name == "vs-http")
    );
    let cl = errors(&r, HarnessId::Claude);
    assert!(
        cl.iter()
            .any(|e| e.contains("~/proj/.mcp.json") && e.contains("「bad」")),
        "{cl:?}"
    );
    assert!(r.assets.iter().any(|a| a.name == "ok"));
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));
}

#[test]
fn broken_plugin_files_are_reported() {
    let fx = fixture::build();
    // Broken manifest of the demo plugin and of the Copilot plugin.
    fixture::write(
        &fx.home
            .join(".claude/plugins/cache/market/demo/1.0.0/.claude-plugin/plugin.json"),
        "{ nope",
    );
    fixture::write(
        &fx.home
            .join(".copilot/installed-plugins/cmarket/cplug/plugin.json"),
        "{ nope",
    );
    // Broken marketplace.json (needed for the plugin without a manifest).
    fixture::write(
        &fx.home
            .join(".claude/plugins/marketplaces/market/.claude-plugin/marketplace.json"),
        "[",
    );
    // An install without installPath.
    fixture::write(
        &fx.home.join(".claude/plugins/installed_plugins.json"),
        &fs::read_to_string(fx.home.join(".claude/plugins/installed_plugins.json"))
            .unwrap()
            .replacen(
                "\"plugins\": {",
                "\"plugins\": {\n    \"nopath@market\": [{\"scope\": \"user\"}],",
                1,
            ),
    );
    let r = scan::scan(&fx.paths);
    let demo = find(&r, Kind::Plugin, "demo");
    assert!(
        demo.warnings
            .iter()
            .any(|w| w.contains("plugin.json") && w.contains("JSON の形式が正しくありません")),
        "{:?}",
        demo.warnings
    );
    let cplug = find(&r, Kind::Plugin, "cplug");
    assert!(cplug.warnings.iter().any(|w| w.contains("plugin.json")));
    let cl = errors(&r, HarnessId::Claude);
    assert!(
        cl.iter()
            .any(|e| e.contains("marketplace.json") && e.contains("JSON の形式")),
        "{cl:?}"
    );
    assert!(
        cl.iter()
            .any(|e| e.contains("「nopath@market」に installPath がありません")),
        "{cl:?}"
    );
}

#[test]
fn unreadable_copilot_plugin_folders_are_reported() {
    let fx = fixture::build();
    // A junction whose target is gone.
    let gone = fx.home.join("gone-market");
    fs::create_dir_all(&gone).unwrap();
    let link = fx.home.join(".copilot/installed-plugins/broken-market");
    junction::create(&gone, &link).unwrap();
    fs::remove_dir(&gone).unwrap();
    let r = scan::scan(&fx.paths);
    let cop = errors(&r, HarnessId::Copilot);
    assert!(
        cop.contains(
            &"~/.copilot/installed-plugins/broken-market のリンク先が見つかりません".to_string()
        ),
        "{cop:?}"
    );
    assert!(r.assets.iter().any(|a| a.name == "cplug"));

    // The plugin root cannot be listed at all (it is a file).
    fs::remove_dir_all(fx.home.join(".copilot/installed-plugins")).unwrap();
    fixture::write(&fx.home.join(".copilot/installed-plugins"), "not a folder");
    let r = scan::scan(&fx.paths);
    assert!(
        errors(&r, HarnessId::Copilot)
            .contains(&"~/.copilot/installed-plugins を読めませんでした".to_string()),
        "{:?}",
        errors(&r, HarnessId::Copilot)
    );
}

/// Every read of the scan and of the content endpoint goes through SafeFs:
/// links of any kind to a credential file never expose it.
#[test]
fn links_to_credentials_never_expose_them() {
    let fx = fixture::build();
    let cred = fx.home.join(".claude/.credentials.json");
    // Hard link as an agent (no privilege needed).
    fs::hard_link(&cred, fx.home.join(".claude/agents/hard.md")).unwrap();
    // Hard link as SKILL.md, reached through a junction.
    let trap = fx.home.join("trap");
    fs::create_dir_all(&trap).unwrap();
    fs::hard_link(&cred, trap.join("SKILL.md")).unwrap();
    junction::create(&trap, fx.home.join(".claude/skills/trap")).unwrap();
    // File symlink as an agent (needs the privilege; skipped without it).
    let symlinked =
        std::os::windows::fs::symlink_file(&cred, fx.home.join(".claude/agents/sym.md")).is_ok();

    let r = scan::scan(&fx.paths);
    let text = serde_json::to_string(&r).unwrap();
    assert!(!text.contains("CRED-SECRET"));
    let mut names = vec!["hard", "trap"];
    if symlinked {
        names.push("sym");
    } else {
        eprintln!("symlink privilege missing: file symlink case skipped");
    }
    for n in names {
        let a = r
            .assets
            .iter()
            .find(|a| a.name == n)
            .unwrap_or_else(|| panic!("{n}"));
        assert_eq!(a.description, "");
        assert!(
            a.warnings.iter().any(|w| w.contains("読みません")),
            "{n}: {:?}",
            a.warnings
        );
        let c = acm_core::content::read(&fx.paths, a);
        assert!(
            matches!(c, Err(acm_core::safefs::ReadError::Denied)),
            "{n}: {c:?}"
        );
    }
}

/// A SKILL.md that links to a file outside its folder is read (through
/// SafeFs) and flagged.
#[test]
fn skill_md_linking_outside_its_folder_is_flagged() {
    let fx = fixture::build();
    let outside = fx.home.join("notes/elsewhere.md");
    fixture::write(
        &outside,
        "---\ndescription: From elsewhere\n---\nOutside body.\n",
    );
    let dir = fx.home.join(".claude/skills/outlink");
    fs::create_dir_all(&dir).unwrap();
    // Hard links are not links in the file system sense; use a symlink when
    // possible, else skip.
    if std::os::windows::fs::symlink_file(&outside, dir.join("SKILL.md")).is_err() {
        eprintln!("symlink privilege missing: skipped");
        return;
    }
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "outlink");
    assert_eq!(a.description, "From elsewhere");
    assert!(
        a.warnings
            .iter()
            .any(|w| w.contains("フォルダーの外") && w.contains("~/notes/elsewhere.md")),
        "{:?}",
        a.warnings
    );
    let c = acm_core::content::read(&fx.paths, a).unwrap().unwrap();
    assert!(c.text.contains("Outside body."));
}

#[test]
fn frontmatter_problems_become_warnings() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let nofm = find(&r, Kind::Skill, "no-frontmatter");
    assert_eq!(nofm.description, "");
    assert!(
        nofm.warnings
            .iter()
            .any(|w| w.contains("frontmatter がありません"))
    );
    let bad = find(&r, Kind::Skill, "bad-yaml");
    assert_eq!(bad.description, "Use when: things");
    assert!(
        bad.warnings
            .iter()
            .any(|w| w.contains("解釈できませんでした"))
    );
}

#[test]
fn agents_commands_plugins() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let helper = find(&r, Kind::Agent, "helper");
    assert_eq!(helper.description, "Helps with things");
    assert_eq!(helper.content_file.as_deref(), Some("helper.md"));
    assert!(
        !r.assets
            .iter()
            .any(|a| a.name == "notes" || a.name == "README")
    );
    assert_eq!(
        readers(find(&r, Kind::Agent, "cop-agent")),
        [(HarnessId::Copilot, Via::Direct)]
    );
    assert_eq!(
        find(&r, Kind::Command, "top").description,
        "Top-level command"
    );
    assert_eq!(
        find(&r, Kind::Command, "nested").path.as_deref(),
        Some("~/.claude/commands/sub/nested.md")
    );

    let demo = find(&r, Kind::Plugin, "demo");
    assert_eq!(demo.description, "Demo plugin from its manifest");
    assert_eq!(demo.source.label, "market");
    assert_eq!(demo.updated_at.as_deref(), Some("2026-01-02T03:04:05.000Z"));
    assert_eq!(
        find(&r, Kind::Plugin, "nodesc").description,
        "Described by the marketplace"
    );
    let ps = find(&r, Kind::Skill, "plugin-skill");
    assert_eq!(readers(ps), [(HarnessId::Claude, Via::Plugin)]);
    assert_eq!(ps.source.label, "demo");
    assert_eq!(ps.enabled, Some(true));
    let dplug = find(&r, Kind::Plugin, "dplug");
    assert_eq!(
        serde_json::to_value(&dplug.source).unwrap()["kind"],
        "manual"
    );
}

#[test]
fn mcp_servers_and_scopes() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let user = find(&r, Kind::Mcp, "user-srv");
    assert_eq!(user.scope, Scope::User);
    let m = user.mcp.as_ref().unwrap();
    assert_eq!(m.command.as_deref(), Some("srv.exe"));
    assert_eq!(m.arg_count, Some(2));
    assert_eq!(
        m.env_keys.as_deref(),
        Some(&["API_KEY".to_string(), "OTHER".to_string()][..])
    );
    assert_eq!(m.config_file.as_deref(), Some("~/.claude.json"));

    let local = find(&r, Kind::Mcp, "local-http");
    assert_eq!(local.scope, Scope::Local);
    assert_eq!(local.project.as_deref(), Some("~/proj"));
    let m = local.mcp.as_ref().unwrap();
    assert_eq!(m.url.as_deref(), Some("https://mcp.example.com/x?…#…"));
    assert_eq!(
        m.header_keys.as_deref(),
        Some(&["Authorization".to_string()][..])
    );

    let proj = find(&r, Kind::Mcp, "proj-sse");
    assert_eq!(proj.scope, Scope::Project);
    assert_eq!(proj.project.as_deref(), Some("~/proj"));
    assert_eq!(
        proj.mcp.as_ref().unwrap().config_file.as_deref(),
        Some("~/proj/.mcp.json")
    );
    assert!(!r.assets.iter().any(|a| a.name == "ignored"));

    let cop = find(&r, Kind::Mcp, "cop-srv");
    assert_eq!(readers(cop), [(HarnessId::Copilot, Via::Direct)]);
    let vs = find(&r, Kind::Mcp, "vs-http");
    assert_eq!(readers(vs), [(HarnessId::Copilot, Via::Direct)]);
    assert_eq!(
        vs.mcp.as_ref().unwrap().config_file.as_deref(),
        Some("~/AppData/Roaming/Code/User/mcp.json")
    );
    assert_eq!(
        vs.mcp.as_ref().unwrap().url.as_deref(),
        Some("https://api.example.com/mcp?…")
    );
    assert!(
        r.assets
            .iter()
            .all(|a| a.kind != Kind::Mcp || a.content_file.is_none())
    );
}

#[test]
fn vscode_location_follows_overridden_appdata() {
    let fx = fixture::build();
    let other = fx.home.join("other-appdata");
    fixture::write(
        &other.join("Code/User/mcp.json"),
        r#"{"servers":{"elsewhere":{"command":"node"}}}"#,
    );
    let r = scan::scan(&fx.paths.clone().with_appdata(&other));
    assert!(r.assets.iter().any(|a| a.name == "elsewhere"));
    assert!(!r.assets.iter().any(|a| a.name == "vs-http"));
}

#[test]
fn secrets_never_serialised() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let text = serde_json::to_string(&r).unwrap();
    for s in fixture::SECRETS {
        assert!(!text.contains(s), "{s} leaked");
    }
    // The absolute temp path never appears either (display paths use `~`).
    let home = fx.home.to_string_lossy().replace('\\', "/");
    assert!(!text.to_lowercase().contains(&home.to_lowercase()));
    // Account data of ~/.claude.json is not carried anywhere.
    assert!(!text.contains("oauthAccount") && !text.contains("numStartups"));
}

#[test]
fn malformed_json_is_an_error_not_empty() {
    let fx = fixture::build();
    fixture::write(&fx.home.join(".copilot/mcp-config.json"), "{ broken");
    fixture::write(
        &fx.home.join(".claude.json"),
        "{\"mcpServers\": {\"SECRET\": ",
    );
    fixture::write(
        &fx.home.join("AppData/Roaming/Code/User/mcp.json"),
        "{ \"servers\": { // x\n",
    );
    let r = scan::scan(&fx.paths);
    assert!(!r.assets.iter().any(|a| a.kind == Kind::Mcp));
    let cop = errors(&r, HarnessId::Copilot);
    assert!(
        cop.contains(
            &"~/.copilot/mcp-config.json を読めませんでした(JSON の形式が正しくありません)"
                .to_string()
        ),
        "{cop:?}"
    );
    assert!(
        cop.iter()
            .any(|e| e.contains("mcp.json") && e.contains("JSONC"))
    );
    let cl = errors(&r, HarnessId::Claude);
    assert!(
        cl.iter()
            .any(|e| e.starts_with("~/.claude.json を読めませんでした"))
    );
    // Even the error text must not quote file contents.
    let text = serde_json::to_string(&r).unwrap();
    assert!(!text.contains("SECRET"));
    // The project's .mcp.json is no longer known (its project list came from
    // ~/.claude.json), and nothing else broke.
    assert!(r.assets.iter().any(|a| a.kind == Kind::Skill));
}

#[test]
fn missing_home_is_empty_without_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let r = scan::scan(&Paths::from_home(tmp.path().join("nothing")));
    assert!(r.assets.is_empty());
    assert!(
        r.harnesses
            .iter()
            .all(|h| !h.detected && h.errors.is_empty())
    );
    assert!(
        !tmp.path().join("nothing").exists(),
        "scan must not create dirs"
    );
}

#[test]
fn ids_are_opaque_and_stable() {
    let fx = fixture::build();
    let a = scan::scan(&fx.paths);
    let b = scan::scan(&fx.paths);
    let ids: Vec<&str> = a.assets.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(
        ids,
        b.assets.iter().map(|x| x.id.as_str()).collect::<Vec<_>>()
    );
    let mut uniq = ids.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), ids.len(), "ids are unique");
    assert!(ids.iter().all(|i| scan::util::is_asset_id(i)));
}

#[test]
fn scan_does_not_write() {
    let fx = fixture::build();
    let before = tree_listing(&fx.home);
    let _ = scan::scan(&fx.paths);
    assert_eq!(before, tree_listing(&fx.home));
}

/// (relative path, size, mtime) of every entry, without following links.
fn tree_listing(dir: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let m = fs::symlink_metadata(e.path()).unwrap();
            out.push((
                e.path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                m.len(),
                m.modified().unwrap(),
            ));
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn optional_symlink_is_treated_like_a_junction() {
    let fx = fixture::build();
    let link = fx.home.join(".claude/skills/sym-skill");
    let target = fx.home.join(".agents/skills/shared-only");
    if std::os::windows::fs::symlink_dir(&target, &link).is_err() {
        eprintln!("symlink privilege missing: skipped");
        return;
    }
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "shared-only");
    assert!(readers(a).contains(&(HarnessId::Claude, Via::Link)));
}

/// Full JSON of the fixture. Set `UPDATE_SNAPSHOTS=1` to rewrite it.
#[test]
fn snapshot_of_full_response() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let actual = serde_json::to_string_pretty(&r).unwrap() + "\n";
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join("fixture_assets.json");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &actual).unwrap();
    }
    let expected = fs::read_to_string(&file)
        .expect("snapshot missing: run with UPDATE_SNAPSHOTS=1")
        .replace("\r\n", "\n");
    assert_eq!(actual, expected);
}
