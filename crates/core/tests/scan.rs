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

/// State of `a` in harness `h` (`None` when it does not read it or the
/// state is unknown).
fn state_in(a: &Asset, h: HarnessId) -> Option<bool> {
    a.readers
        .iter()
        .find(|r| r.harness == h)
        .and_then(|r| r.enabled)
}

/// The harness's errors, in Japanese.
fn errors(r: &AssetsResponse, h: HarnessId) -> Vec<String> {
    r.harnesses[h.index()]
        .errors
        .iter()
        .map(|e| e.ja().to_string())
        .collect()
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
            (HarnessId::Strata, true),
        ]
    );
    let names: Vec<&str> = r.harnesses.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        ["Claude Code", "Copilot", "OpenCode", "Codex", "Strata"]
    );
    assert!(
        r.harnesses
            .iter()
            .all(|h| h.id == HarnessId::Claude || h.errors.is_empty()),
        "{:?}",
        r.harnesses
    );

    // Strata: neither $DSH_HOME nor $STRATA_HOME → not detected, and it no
    // longer reads the shared folder.
    let none = fx
        .paths
        .clone()
        .with_dsh_home(fx.home.join("no-dsh"))
        .with_strata_home(fx.home.join("no-strata"));
    let r = scan::scan(&none);
    assert!(!r.harnesses[HarnessId::Strata.index()].detected);
    let a = find(&r, Kind::Skill, "shared-only");
    assert!(!readers(a).contains(&(HarnessId::Strata, Via::Shared)));
    assert!(!r.assets.iter().any(|a| a.name == "st-agent-skill"));
    // Either root alone is enough.
    fs::create_dir_all(fx.home.join("dsh-elsewhere")).unwrap();
    for p in [
        none.clone().with_dsh_home(fx.home.join("dsh-elsewhere")),
        none.clone().with_strata_home(fx.home.join(".strata")),
    ] {
        let r = scan::scan(&p);
        assert!(r.harnesses[HarnessId::Strata.index()].detected);
        let a = find(&r, Kind::Skill, "shared-only");
        assert!(readers(a).contains(&(HarnessId::Strata, Via::Shared)));
    }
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
            (HarnessId::Strata, Via::Shared),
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
            (HarnessId::Copilot, Via::Shared),
            // OpenCode reads ~/.claude/skills too.
            (HarnessId::Opencode, Via::Shared),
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
            (HarnessId::Strata, Via::Shared),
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
    // Off in Claude and Copilot, but OpenCode still reads it.
    let off = find(&r, Kind::Skill, "off-skill");
    assert_eq!(off.enabled, Some(true));
    assert_eq!(state_in(off, HarnessId::Claude), Some(false));
    assert_eq!(state_in(off, HarnessId::Copilot), Some(false));
    assert_eq!(state_in(off, HarnessId::Opencode), Some(true));
    assert!(off.warnings.is_empty(), "{:?}", off.warnings);
    // Off for every harness that reads it.
    assert_eq!(find(&r, Kind::Skill, "synced-skill").enabled, Some(false));
    assert_eq!(find(&r, Kind::Skill, "cx-skill-off").enabled, Some(false));
    let partly = find(&r, Kind::Skill, "claude-off");
    assert_eq!(partly.enabled, Some(true));
    assert_eq!(state_in(partly, HarnessId::Claude), Some(false));
    assert_eq!(state_in(partly, HarnessId::Copilot), Some(true));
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
            .any(|w| w.ja().contains("plugin.json")
                && w.ja().contains("JSON の形式が正しくありません")),
        "{:?}",
        demo.warnings
    );
    let cplug = find(&r, Kind::Plugin, "cplug");
    assert!(
        cplug
            .warnings
            .iter()
            .any(|w| w.ja().contains("plugin.json"))
    );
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
            a.warnings.iter().any(|w| w.ja().contains("読みません")),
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
            .any(|w| w.ja().contains("フォルダーの外") && w.ja().contains("~/notes/elsewhere.md")),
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
            .any(|w| w.ja().contains("frontmatter がありません"))
    );
    let bad = find(&r, Kind::Skill, "bad-yaml");
    assert_eq!(bad.description, "Use when: things");
    assert!(
        bad.warnings
            .iter()
            .any(|w| w.ja().contains("解釈できませんでした"))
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
    assert!(!r.assets.iter().any(|a| a.kind == Kind::Mcp
        && matches!(a.readers[0].harness, HarnessId::Claude | HarnessId::Copilot)));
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

/// `v` with every sentence (`{"ja": …, "en": …}`) replaced by one language
/// (`"ja"` or `"en"`).
fn projected(v: serde_json::Value, lang: &str) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(m)
            if m.len() == 2
                && m.get("ja").is_some_and(Value::is_string)
                && m.get("en").is_some_and(Value::is_string) =>
        {
            m[lang].clone()
        }
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| (k, projected(v, lang)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(|v| projected(v, lang)).collect()),
        other => other,
    }
}

/// `actual` against `tests/snapshots/<name>` (rewritten first with
/// `UPDATE_SNAPSHOTS=1`).
fn check_snapshot(name: &str, actual: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, actual).unwrap();
    }
    let expected = fs::read_to_string(&file)
        .unwrap_or_else(|_| panic!("snapshot {name} missing: run with UPDATE_SNAPSHOTS=1"))
        .replace("\r\n", "\n");
    assert_eq!(actual, expected, "{name}");
}

/// Full JSON of the fixture, projected to each language. The Japanese one
/// is the response from before the English came in, unchanged (a change
/// there is a Japanese sentence that moved); the English one is for a
/// person to read the English as a whole, and must hold no Japanese.
/// Set `UPDATE_SNAPSHOTS=1` to rewrite them.
///
/// P5 (update methods) left every state as it was and added `updateInfo`
/// and `updates`. The nine assets that were "unchecked" before:
///
/// - `linked-skill`: the lock file's skill; acm can check and update it.
/// - `plugin-skill`, `cx-plugin-skill`: inside a plugin, they show what is
///   known of their plugin (`viaPlugin`, `parent`).
/// - `demo`, `nodesc` (Claude Code), `cplug` (Copilot): checked against the
///   local copy of the marketplace; the update itself is left to the CLI
///   for now (the reason and the command to run).
/// - `cx-plugin`, `cx-plugin-off`, `cx-orphan`: Codex has no command to
///   update one plugin, so acm cannot check them (the reason).
///
/// The lock entries added for P5 show the other cases: `aliased-skill` and
/// `copied-skill` (checked, not updated by acm), `root-skill` (not
/// checked), `env-skill` (checked and updated), `local-skill` and
/// `untyped-skill` (not from GitHub: no source, "unknown").
#[test]
fn snapshot_of_full_response() {
    let fx = fixture::build();
    let r = serde_json::to_value(scan::scan(&fx.paths)).unwrap();
    let ja = serde_json::to_string_pretty(&projected(r.clone(), "ja")).unwrap() + "\n";
    check_snapshot("fixture_assets.json", &ja);
    let en = serde_json::to_string_pretty(&projected(r, "en")).unwrap() + "\n";
    let japanese: Vec<&str> = en
        .lines()
        .filter(|l| acm_core::text::has_japanese(l))
        .collect();
    assert!(japanese.is_empty(), "Japanese in English: {japanese:#?}");
    check_snapshot("fixture_assets.en.json", &en);
}

/// The size of `GET /api/assets` on the fixture (compact JSON, as sent):
/// the Japanese projection is the size from before the sentences carried
/// both languages. The numbers are in `docs/PLAN.md`; run with
/// `--nocapture` to see them. The bound only catches a large regression.
#[test]
fn response_size_with_both_languages() {
    let fx = fixture::build();
    let r = serde_json::to_value(scan::scan(&fx.paths)).unwrap();
    let before = serde_json::to_string(&projected(r.clone(), "ja"))
        .unwrap()
        .len();
    let both = serde_json::to_string(&r).unwrap().len();
    let ratio = both as f64 / before as f64;
    println!("assets JSON: ja only {before} bytes, both languages {both} bytes ({ratio:.3}x)");
    assert!(ratio < 1.5, "{before} -> {both}");
}

fn mcp_of(a: &Asset) -> &acm_core::model::McpSummary {
    a.mcp.as_ref().unwrap()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn opencode_assets() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let only_oc = |a: &Asset| readers(a) == [(HarnessId::Opencode, Via::Direct)];

    // Agents: `agent/**`, `agents/`, `mode/`; switches in config and frontmatter.
    let a = find(&r, Kind::Agent, "oc-agent");
    assert!(only_oc(a));
    assert_eq!(a.description, "OpenCode agent");
    assert_eq!(a.enabled, Some(true));
    assert_eq!(
        find(&r, Kind::Agent, "oc-nested-agent").path.as_deref(),
        Some("~/.config/opencode/agent/team/oc-nested-agent.md")
    );
    assert_eq!(find(&r, Kind::Agent, "oc-agent-off").enabled, Some(false));
    assert_eq!(find(&r, Kind::Agent, "oc-mode").enabled, Some(false));
    // Commands from both folder spellings.
    assert!(only_oc(find(&r, Kind::Command, "oc-cmd")));
    assert!(only_oc(find(&r, Kind::Command, "oc-cmd2")));
    // Skills: own folders (both spellings, nested) and Claude's folder.
    assert!(only_oc(find(&r, Kind::Skill, "oc-skill")));
    assert_eq!(
        find(&r, Kind::Skill, "oc-grouped").path.as_deref(),
        Some("~/.config/opencode/skill/group/oc-grouped")
    );
    let synced = find(&r, Kind::Skill, "synced-skill");
    assert_eq!(readers(synced), [(HarnessId::Opencode, Via::Shared)]);
    assert_eq!(synced.enabled, Some(false), "permission.skill denies it");
    let real = find(&r, Kind::Skill, "real-skill");
    assert_eq!(state_in(real, HarnessId::Opencode), Some(false));
    assert_eq!(state_in(real, HarnessId::Claude), Some(true));

    // MCP: V1 (opencode.jsonc) and V2 (opencode.json).
    let m = mcp_of(find(&r, Kind::Mcp, "oc-local"));
    assert_eq!(m.command.as_deref(), Some("oc-srv.exe"));
    assert_eq!(m.arg_count, Some(2));
    assert_eq!(m.env_keys, Some(strs(&["OC_KEY"])));
    assert_eq!(
        m.config_file.as_deref(),
        Some("~/.config/opencode/opencode.jsonc")
    );
    let remote = find(&r, Kind::Mcp, "oc-remote");
    assert_eq!(remote.enabled, Some(true));
    let m = mcp_of(remote);
    assert_eq!(m.transport, acm_core::model::Transport::Http);
    assert_eq!(m.url.as_deref(), Some("https://oc.example.com/mcp?…"));
    assert_eq!(m.header_keys, Some(strs(&["Authorization"])));
    assert_eq!(find(&r, Kind::Mcp, "oc-off").enabled, Some(false));
    let v2 = find(&r, Kind::Mcp, "oc-v2");
    assert_eq!(v2.enabled, Some(false));
    assert_eq!(
        mcp_of(v2).config_file.as_deref(),
        Some("~/.config/opencode/opencode.json")
    );

    // Plugins: a local file and an npm spec; other files are not plugins.
    let p = find(&r, Kind::Plugin, "oc-plugin");
    assert_eq!(
        p.path.as_deref(),
        Some("~/.config/opencode/plugin/oc-plugin.ts")
    );
    assert_eq!(p.enabled, Some(true));
    assert!(only_oc(find(&r, Kind::Plugin, "oc-npm-plugin@1.2.3")));
    assert!(
        !r.assets
            .iter()
            .any(|a| a.name == "README" && a.kind == Kind::Plugin)
    );
}

#[test]
fn codex_assets() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let only_cx = |a: &Asset| readers(a) == [(HarnessId::Codex, Via::Direct)];

    let stdio = find(&r, Kind::Mcp, "cx-stdio");
    assert!(only_cx(stdio));
    assert_eq!(stdio.enabled, Some(true));
    let m = mcp_of(stdio);
    assert_eq!(m.command.as_deref(), Some("npx"));
    assert_eq!(m.arg_count, Some(2));
    assert_eq!(m.env_keys, Some(strs(&["CX_FORWARD", "CX_KEY"])));
    assert_eq!(m.config_file.as_deref(), Some("~/.codex/config.toml"));
    let m = mcp_of(find(&r, Kind::Mcp, "cx-http"));
    assert_eq!(m.transport, acm_core::model::Transport::Http);
    assert_eq!(m.url.as_deref(), Some("https://cx.example.com/mcp?…"));
    assert_eq!(m.header_keys, Some(strs(&["Authorization", "X-Api-Key"])));
    let off = find(&r, Kind::Mcp, "cx-off");
    assert_eq!(off.enabled, Some(false));
    assert_eq!(mcp_of(off).command.as_deref(), Some("cx-off.exe"));

    // Plugins: the config's switches, the cache's manifests.
    let p = find(&r, Kind::Plugin, "cx-plugin");
    assert_eq!(p.enabled, Some(true));
    assert_eq!(p.description, "Codex plugin from its manifest");
    assert_eq!(p.source.label, "cx-market");
    assert_eq!(find(&r, Kind::Plugin, "cx-plugin-off").enabled, Some(false));
    let orphan = find(&r, Kind::Plugin, "cx-orphan");
    assert_eq!(orphan.enabled, None);
    assert!(
        orphan
            .warnings
            .iter()
            .any(|w| w.ja().contains("記録がない"))
    );
    let ps = find(&r, Kind::Skill, "cx-plugin-skill");
    assert_eq!(readers(ps), [(HarnessId::Codex, Via::Plugin)]);
    assert_eq!(ps.source.label, "cx-plugin");

    // Skills, prompts (top level only), agents (TOML).
    assert!(only_cx(find(&r, Kind::Skill, "cx-skill")));
    assert!(
        !r.assets.iter().any(|a| a.name == "sys-skill"),
        "hidden .system"
    );
    let prompt = find(&r, Kind::Command, "cx-prompt");
    assert!(only_cx(prompt));
    assert_eq!(prompt.description, "Codex custom prompt");
    assert!(!r.assets.iter().any(|a| a.name == "deeper"));
    let agent = find(&r, Kind::Agent, "cx-agent");
    assert!(only_cx(agent));
    assert_eq!(agent.description, "Codex custom agent");
    // A TOML agent may carry config with secrets: no raw content is served.
    assert_eq!(agent.content_file, None);
    assert!(matches!(
        acm_core::content::read(&fx.paths, agent),
        Ok(None)
    ));
}

#[test]
fn strata_assets() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let own = [(HarnessId::Strata, Via::Direct)];
    assert_eq!(readers(find(&r, Kind::Skill, "dsh-skill")), own);
    assert_eq!(readers(find(&r, Kind::Skill, "st-agent-skill")), own);
    let created = find(&r, Kind::Skill, "st-created");
    assert_eq!(readers(created), own);
    assert_eq!(created.enabled, Some(false), "skillPreferences switch");

    let http = find(&r, Kind::Mcp, "st-http");
    assert_eq!(readers(http), own);
    assert_eq!(http.enabled, Some(true));
    assert_eq!(http.description, "Strata web tool server");
    let m = mcp_of(http);
    assert_eq!(m.url.as_deref(), Some("https://st.example.com/mcp?…"));
    assert_eq!(m.config_file.as_deref(), Some("~/.strata/data/state.json"));
    let prog = find(&r, Kind::Mcp, "st-prog");
    assert_eq!(prog.enabled, Some(false));
    assert_eq!(mcp_of(prog).command.as_deref(), Some("st-srv.exe"));
    assert_eq!(mcp_of(prog).arg_count, Some(2));
    // Instruction and command tools are not MCP servers of their own.
    assert!(!r.assets.iter().any(|a| a.name == "st-instr"));
}

#[test]
fn malformed_toml_and_jsonc_are_errors_not_empty() {
    let fx = fixture::build();
    fixture::write(
        &fx.home.join(".codex/config.toml"),
        "[mcp_servers.x\ncommand = \"SECRET-cmd\"\n",
    );
    fixture::write(
        &fx.home.join(".config/opencode/opencode.jsonc"),
        "{\n  // x\n  \"mcp\": {\"a\": SECRET-value,\n",
    );
    fixture::write(
        &fx.home.join(".strata/data/state.json"),
        "{\"agentTools\": [SECRET",
    );
    let r = scan::scan(&fx.paths);
    let cx = errors(&r, HarnessId::Codex);
    assert_eq!(
        cx,
        ["~/.codex/config.toml を読めませんでした(TOML の形式が正しくありません)"],
        "{cx:?}"
    );
    let oc = errors(&r, HarnessId::Opencode);
    assert_eq!(
        oc,
        ["~/.config/opencode/opencode.jsonc を読めませんでした(JSONC の形式が正しくありません)"]
    );
    let st = errors(&r, HarnessId::Strata);
    assert_eq!(
        st,
        ["~/.strata/data/state.json を読めませんでした(JSON の形式が正しくありません)"]
    );
    // Nothing from the broken files; the rest still works.
    for n in ["cx-stdio", "oc-local", "st-http"] {
        assert!(!r.assets.iter().any(|a| a.name == n), "{n}");
    }
    assert!(
        r.assets.iter().any(|a| a.name == "oc-v2"),
        "opencode.json is fine"
    );
    assert!(r.assets.iter().any(|a| a.name == "cx-skill"));
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));

    // Valid files with unexpected shapes are errors too.
    fixture::write(
        &fx.home.join(".codex/config.toml"),
        "mcp_servers = 3\nplugins = []\n",
    );
    fixture::write(
        &fx.home.join(".config/opencode/opencode.jsonc"),
        r#"{"mcp": {"no-type": {"enabled": true}}, "plugin": "x"}"#,
    );
    fixture::write(
        &fx.home.join(".strata/data/state.json"),
        r#"{"agentTools": {"custom": {"x": 1}}}"#,
    );
    let r = scan::scan(&fx.paths);
    let cx = errors(&r, HarnessId::Codex);
    assert!(
        cx.iter()
            .any(|e| e.contains("mcp_servers を読めませんでした")),
        "{cx:?}"
    );
    assert!(
        cx.iter().any(|e| e.contains("plugins を読めませんでした")),
        "{cx:?}"
    );
    let oc = errors(&r, HarnessId::Opencode);
    assert!(oc.iter().any(|e| e.contains("「no-type」")), "{oc:?}");
    assert!(
        oc.iter().any(|e| e.contains("plugin を読めませんでした")),
        "{oc:?}"
    );
    let st = errors(&r, HarnessId::Strata);
    assert!(st.iter().any(|e| e.contains("agentTools.custom")), "{st:?}");
}

/// Codex and the Strata app follow their moved homes.
#[test]
fn moved_homes_are_followed() {
    let fx = fixture::build();
    let cx = fx.home.join("cx-elsewhere");
    fixture::write(
        &cx.join("config.toml"),
        "[mcp_servers.moved]\ncommand = \"node\"\n",
    );
    let st = fx.home.join("st-elsewhere");
    fixture::write(
        &st.join("data/state.json"),
        r#"{"agentTools":{"custom":[{"name":"st-moved","kind":"server","address":"node"}]}}"#,
    );
    let oc = fx.home.join("xdg");
    fixture::write(
        &oc.join("opencode/opencode.json"),
        r#"{"mcp":{"oc-moved":{"type":"local","command":["node"]}}}"#,
    );
    let p = fx
        .paths
        .clone()
        .with_codex_home(&cx)
        .with_strata_home(&st)
        .with_config_home(&oc);
    let r = scan::scan(&p);
    for n in ["moved", "st-moved", "oc-moved"] {
        assert!(r.assets.iter().any(|a| a.name == n), "{n}");
    }
    for n in ["cx-stdio", "st-http", "oc-local", "cx-skill", "oc-skill"] {
        assert!(!r.assets.iter().any(|a| a.name == n), "{n}");
    }
}

/// The credential files of OpenCode, Codex and DeepSeek Harness are never
/// read, even through a hard link that looks like a skill.
#[test]
fn other_harness_credentials_are_denied() {
    let fx = fixture::build();
    for (i, cred) in [
        ".dsh/.credentials.yaml",
        ".strata/data/agent/home/.credentials.yaml",
        ".local/share/opencode/auth.json",
        ".codex/auth.json",
    ]
    .iter()
    .enumerate()
    {
        let dir = fx.home.join(format!(".agents/skills/cred-{i}"));
        fs::create_dir_all(&dir).unwrap();
        fs::hard_link(fx.home.join(cred), dir.join("SKILL.md")).unwrap();
    }
    let r = scan::scan(&fx.paths);
    for i in 0..4 {
        let a = find(&r, Kind::Skill, &format!("cred-{i}"));
        assert!(
            a.warnings.iter().any(|w| w.ja().contains("読みません")),
            "{i}: {:?}",
            a.warnings
        );
        assert!(matches!(
            acm_core::content::read(&fx.paths, a),
            Err(acm_core::safefs::ReadError::Denied)
        ));
    }
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));
}

/// A plugin key from config.toml must not reach files outside the plugin
/// cache (review finding: `[plugins."..\..\..\X@m"]`).
#[test]
fn codex_plugin_names_cannot_leave_the_cache() {
    let fx = fixture::build();
    // `cache/m/..\..\..\X` would be `~/.codex/X`.
    fixture::write(
        &fx.home.join(".codex/X/1.0/.codex-plugin/plugin.json"),
        r#"{"name":"X","description":"OUTSIDE-CACHE"}"#,
    );
    let cfg = fs::read_to_string(fx.home.join(".codex/config.toml")).unwrap();
    fixture::write(
        &fx.home.join(".codex/config.toml"),
        &format!(
            "{cfg}\n[plugins.'..\\..\\..\\X@m']\nenabled = true\n\n[plugins.'../../../X@m']\nenabled = true\n\n[plugins.'X@..']\nenabled = true\n"
        ),
    );
    let r = scan::scan(&fx.paths);
    let text = serde_json::to_string(&r).unwrap();
    assert!(!text.contains("OUTSIDE-CACHE"), "read outside the cache");
    for name in [r"..\..\..\X", "../../../X", "X"] {
        let a = r
            .assets
            .iter()
            .find(|a| a.kind == Kind::Plugin && a.name == name)
            .unwrap_or_else(|| panic!("{name} missing"));
        assert!(
            a.warnings.iter().any(|w| w.ja().contains("区切り文字")),
            "{name}: {:?}",
            a.warnings
        );
        assert_eq!(a.path.as_deref(), Some("~/.codex/config.toml"));
        assert_eq!(a.enabled, Some(true));
    }
    // Ordinary names still find their cache.
    assert_eq!(
        find(&r, Kind::Plugin, "cx-plugin").description,
        "Codex plugin from its manifest"
    );
}

/// `**/SKILL.md` readers stop at a folder that is a skill, and never enter
/// `node_modules`; folders without a SKILL.md are searched.
#[test]
fn nested_skill_search_rules() {
    let fx = fixture::build();
    let s = |rel: &str, name: &str| {
        fixture::write(
            &fx.home.join(".agents/skills").join(rel).join("SKILL.md"),
            &format!("---\nname: {name}\ndescription: x\n---\n"),
        );
    };
    s("outer", "outer");
    s("outer/inner", "inner-of-a-skill");
    s("group/grouped", "grouped-shared");
    s("node_modules/pkg", "from-node-modules");
    let r = scan::scan(&fx.paths);
    assert!(r.assets.iter().any(|a| a.name == "outer"));
    assert!(
        !r.assets.iter().any(|a| a.name == "inner-of-a-skill"),
        "a skill folder is not searched further"
    );
    assert!(!r.assets.iter().any(|a| a.name == "from-node-modules"));
    // Only the harnesses that search `**/SKILL.md` see the grouped skill.
    assert_eq!(
        readers(find(&r, Kind::Skill, "grouped-shared")),
        [
            (HarnessId::Opencode, Via::Shared),
            (HarnessId::Codex, Via::Shared),
        ]
    );
}

/// With `DSH_HOME` and `XDG_DATA_HOME` moved, the credential files at the
/// moved and at the default locations are both refused.
#[test]
fn moved_credential_locations_are_denied() {
    let fx = fixture::build();
    let dsh = fx.home.join("dsh-moved");
    let data = fx.home.join("xdg-data");
    fixture::write(&dsh.join(".credentials.yaml"), "key: MOVED-DSH-SECRET\n");
    fixture::write(
        &data.join("opencode/auth.json"),
        r#"{"k":"MOVED-OC-SECRET"}"#,
    );
    let paths = fx.paths.clone().with_dsh_home(&dsh).with_data_home(&data);
    let creds = [
        dsh.join(".credentials.yaml"),
        fx.home.join(".dsh/.credentials.yaml"),
        data.join("opencode/auth.json"),
        fx.home.join(".local/share/opencode/auth.json"),
    ];
    for (i, cred) in creds.iter().enumerate() {
        let dir = fx.home.join(format!(".agents/skills/moved-cred-{i}"));
        fs::create_dir_all(&dir).unwrap();
        fs::hard_link(cred, dir.join("SKILL.md")).unwrap();
    }
    let r = scan::scan(&paths);
    for i in 0..creds.len() {
        let a = find(&r, Kind::Skill, &format!("moved-cred-{i}"));
        assert!(
            a.warnings.iter().any(|w| w.ja().contains("読みません")),
            "{i}: {:?}",
            a.warnings
        );
        assert!(matches!(
            acm_core::content::read(&paths, a),
            Err(acm_core::safefs::ReadError::Denied)
        ));
    }
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));
}
