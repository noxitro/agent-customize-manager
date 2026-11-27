//! Switching assets off and on in a fake HOME (P4a). Nothing here touches
//! the real profile: every path comes from the fixture's temp dir.

mod fixture;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use acm_core::model::{Asset, AssetsResponse, HarnessId, Kind};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::Text;
use acm_core::write::display;
use acm_core::write::engine::{
    self, Change, Format, Hooks, LinkKind, Plan, PlanKind, Role, Snap, WriteError,
};
use acm_core::write::toggle::{self, PlanError, Request};

fn find<'a>(r: &'a AssetsResponse, kind: Kind, name: &str) -> &'a Asset {
    r.assets
        .iter()
        .find(|a| a.kind == kind && a.name == name)
        .unwrap_or_else(|| panic!("{kind:?} {name} missing"))
}

fn state_in(a: &Asset, h: HarnessId) -> Option<bool> {
    a.readers
        .iter()
        .find(|r| r.harness == h)
        .and_then(|r| r.enabled)
}

/// Every file under the fake home (bytes), the backups and logs of acm aside.
fn tree(home: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let ft = fs::symlink_metadata(&p).unwrap().file_type();
            if ft.is_symlink() {
                out.insert(
                    p.clone(),
                    format!("link:{:?}", fs::read_link(&p).unwrap()).into_bytes(),
                );
            } else if ft.is_dir() {
                walk(&p, out);
            } else if let Ok(b) = fs::read(&p) {
                out.insert(p, b);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(home, &mut out);
    out.retain(|p, _| !p.starts_with(home.join(".acm")));
    out
}

fn plan(
    paths: &Paths,
    kind: Kind,
    name: &str,
    on: bool,
    only: Option<HarnessId>,
) -> Result<Plan, PlanError> {
    let r = scan::scan(paths);
    let a = find(&r, kind, name);
    toggle::plan_toggle(
        paths,
        &r,
        &Request {
            asset_id: a.id.clone(),
            enabled: on,
            harnesses: only.map(|h| vec![h]),
        },
    )
}

fn toggle_ok(paths: &Paths, kind: Kind, name: &str, on: bool, only: Option<HarnessId>) -> Plan {
    let p = plan(paths, kind, name, on, only)
        .unwrap_or_else(|e| panic!("plan {kind:?} {name} {on}: {e}"));
    engine::apply(paths, &p, &Hooks::default())
        .unwrap_or_else(|e| panic!("apply {kind:?} {name} {on}: {e}"));
    p
}

/// Off, then on again: the state flips and every file is back byte for byte.
#[test]
fn every_switch_round_trips_byte_for_byte() {
    let cases: &[(Kind, &str, HarnessId)] = &[
        (Kind::Skill, "bad-yaml", HarnessId::Claude),
        (Kind::Skill, "cop-only", HarnessId::Copilot),
        (Kind::Skill, "oc-skill", HarnessId::Opencode),
        (Kind::Skill, "cx-skill", HarnessId::Codex),
        (Kind::Skill, "shared-only", HarnessId::Copilot),
        (Kind::Command, "top", HarnessId::Claude),
        (Kind::Command, "oc-cmd", HarnessId::Opencode),
        (Kind::Command, "cx-prompt", HarnessId::Codex),
        (Kind::Agent, "helper", HarnessId::Claude),
        (Kind::Agent, "cop-agent", HarnessId::Copilot),
        (Kind::Agent, "oc-agent", HarnessId::Opencode),
        (Kind::Agent, "cx-agent", HarnessId::Codex),
        (Kind::Mcp, "user-srv", HarnessId::Claude),
        (Kind::Mcp, "local-http", HarnessId::Claude),
        (Kind::Mcp, "proj-sse", HarnessId::Claude),
        (Kind::Mcp, "cop-srv", HarnessId::Copilot),
        (Kind::Mcp, "oc-local", HarnessId::Opencode),
        (Kind::Mcp, "cx-stdio", HarnessId::Codex),
        (Kind::Plugin, "cx-plugin", HarnessId::Codex),
    ];
    for &(kind, name, h) in cases {
        let fx = fixture::build();
        let before = tree(&fx.home);
        toggle_ok(&fx.paths, kind, name, false, Some(h));
        let r = scan::scan(&fx.paths);
        let a = find(&r, kind, name);
        assert_eq!(
            state_in(a, h),
            Some(false),
            "{kind:?} {name} is off in {h:?}"
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        // Moved items are listed as moved by acm, with their old id.
        let mid = tree(&fx.home);
        assert_ne!(mid, before, "{kind:?} {name}: something was written");
        toggle_ok(&fx.paths, kind, name, true, Some(h));
        let r = scan::scan(&fx.paths);
        assert_eq!(
            state_in(find(&r, kind, name), h),
            Some(true),
            "{kind:?} {name} is on again"
        );
        let after = tree(&fx.home);
        for (p, b) in &before {
            assert_eq!(after.get(p), Some(b), "{kind:?} {name}: {p:?} differs");
        }
        assert_eq!(
            after.len(),
            before.len(),
            "{kind:?} {name}: files added or removed"
        );
    }
}

/// JSONC comments and TOML comments and layout survive a switch.
#[test]
fn comments_and_layout_are_kept() {
    let fx = fixture::build();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    toggle_ok(
        &fx.paths,
        Kind::Skill,
        "oc-skill",
        false,
        Some(HarnessId::Opencode),
    );
    let text = fs::read_to_string(&jsonc).unwrap();
    for keep in [
        "// global config",
        "/* hidden from OpenCode only */",
        "\"synced-skill\": \"deny\",\n",
    ] {
        assert!(text.contains(keep), "{keep} lost:\n{text}");
    }
    assert!(text.contains("\"oc-skill\": \"deny\""), "{text}");
    let toml = fx.paths.codex_config();
    let original = fs::read_to_string(&toml).unwrap();
    toggle_ok(&fx.paths, Kind::Mcp, "cx-stdio", false, None);
    let text = fs::read_to_string(&toml).unwrap();
    assert!(
        text.contains("env_vars = [\"CX_FORWARD\"]\nenabled = false\n"),
        "{text}"
    );
    // Only that line was added.
    assert_eq!(
        text.replace(
            "enabled = false\n\n[mcp_servers.cx-http]",
            "\n[mcp_servers.cx-http]"
        ),
        original
    );
}

/// A skill read by several harnesses: the list switch turns every
/// switchable harness off; Strata is left alone and says why.
#[test]
fn shared_skill_switches_every_harness_but_strata() {
    let fx = fixture::build();
    let before = tree(&fx.home);
    let p = toggle_ok(&fx.paths, Kind::Skill, "linked-skill", false, None);
    let who: Vec<HarnessId> = p.effects.iter().map(|e| e.harness).collect();
    assert_eq!(
        who,
        [
            HarnessId::Claude,
            HarnessId::Copilot,
            HarnessId::Opencode,
            HarnessId::Codex
        ]
    );
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(p.skipped[0].harness, HarnessId::Strata);
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "linked-skill");
    for h in &who {
        assert_eq!(state_in(a, *h), Some(false), "{h:?}");
    }
    assert_eq!(state_in(a, HarnessId::Strata), Some(true));
    // The junctions and their target are untouched.
    let target = fx.home.join(".agents/skills/linked-skill/SKILL.md");
    assert_eq!(before.get(&target), tree(&fx.home).get(&target));
    assert!(
        fs::symlink_metadata(fx.home.join(".claude/skills/linked-skill"))
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // Restoring the backup puts every file back.
    let restore = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(restore.kind, PlanKind::Restore);
    engine::apply(&fx.paths, &restore, &Hooks::default()).unwrap();
    assert_eq!(tree(&fx.home), before);
    // A second restore of the same backup has nothing to do.
    assert!(engine::plan_restore(&fx.paths, &p.backup_id).is_err());
    // The restore made its own backup, which undoes the restore.
    let list = engine::list_backups(&fx.paths);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|m| m.status == "applied"));
}

#[test]
fn backup_holds_the_old_bytes() {
    let fx = fixture::build();
    let settings = fx.paths.claude_settings();
    let original = fs::read(&settings).unwrap();
    let p = toggle_ok(
        &fx.paths,
        Kind::Skill,
        "real-skill",
        false,
        Some(HarnessId::Claude),
    );
    let m = engine::read_backup(&fx.paths, &p.backup_id).expect("backup listed");
    assert_eq!(m.status, "applied");
    let e = m.entries.iter().find(|e| e.path == settings).unwrap();
    let blob = fx
        .paths
        .backups_dir()
        .join(&p.backup_id)
        .join(e.blob.as_ref().unwrap());
    assert_eq!(fs::read(blob).unwrap(), original);
    assert_ne!(fs::read(&settings).unwrap(), original);
}

/// The file changed between the plan and the approval: nothing is written.
#[test]
fn a_file_changed_after_the_plan_stops_the_apply() {
    let fx = fixture::build();
    let p = plan(&fx.paths, Kind::Mcp, "local-http", false, None).unwrap();
    let file = fx.paths.claude_json();
    let mut text = fs::read_to_string(&file).unwrap();
    text = text.replace("\"numStartups\": 3", "\"numStartups\": 4");
    fs::write(&file, &text).unwrap();
    let err = engine::apply(&fx.paths, &p, &Hooks::default()).unwrap_err();
    assert!(matches!(err, WriteError::Stale(_)), "{err:?}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        text,
        "the other program's change stays"
    );
    assert!(
        engine::list_backups(&fx.paths).is_empty(),
        "no backup, nothing written"
    );
}

/// A broken file is never treated as empty.
#[test]
fn unparsable_files_stop_the_plan() {
    let fx = fixture::build();
    fs::write(fx.paths.copilot_settings(), "{\"disabledSkills\": [").unwrap();
    let err = plan(
        &fx.paths,
        Kind::Skill,
        "cop-only",
        false,
        Some(HarnessId::Copilot),
    )
    .unwrap_err();
    assert_eq!(err.code(), "parse", "{err}");
    fs::write(
        fx.paths.codex_config(),
        "[mcp_servers.cx-stdio\ncommand = 1",
    )
    .unwrap();
    let r = scan::scan(&fx.paths);
    // The scan reports it; the switch refuses.
    assert!(!r.harnesses[HarnessId::Codex.index()].errors.is_empty());
    let cx = r
        .assets
        .iter()
        .find(|a| a.kind == Kind::Skill && a.name == "cx-skill")
        .unwrap();
    let err = toggle::plan_toggle(
        &fx.paths,
        &r,
        &Request {
            asset_id: cx.id.clone(),
            enabled: false,
            harnesses: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "parse", "{err}");
}

/// Credential files and `.env` are never written, not even through a hard
/// link with a harmless name.
#[test]
fn credential_files_are_never_written() {
    let fx = fixture::build();
    let fs_guard = acm_core::safefs::SafeFs::new(&fx.paths);
    for p in fx.paths.denied_files() {
        let e = engine::check_path(&fx.paths, &fs_guard, &p, false).unwrap_err();
        assert!(matches!(e, WriteError::Denied(_)), "{p:?}");
    }
    assert!(matches!(
        engine::check_path(&fx.paths, &fs_guard, &fx.home.join("proj/.env"), false),
        Err(WriteError::Denied(_))
    ));
    // Copilot's settings replaced by a hard link to Claude's credentials.
    let cred = fx.paths.claude_credentials();
    let secret = fs::read(&cred).unwrap();
    let settings = fx.paths.copilot_settings();
    fs::remove_file(&settings).unwrap();
    fs::hard_link(&cred, &settings).unwrap();
    let err = plan(
        &fx.paths,
        Kind::Skill,
        "cop-only",
        false,
        Some(HarnessId::Copilot),
    )
    .unwrap_err();
    assert_eq!(err.code(), "denied", "{err}");
    // A hand-made plan aimed at it is refused at apply time too.
    let forged = Plan::new(
        PlanKind::Toggle,
        Text::verbatim("forged"),
        None,
        Some(false),
        vec![Change {
            path: settings.clone(),
            before: Snap::File(secret.clone()),
            after: Snap::File(b"{}".to_vec()),
            format: Format::Json,
            role: Role::Config,
            summary: None,
            warning: None,
        }],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let err = engine::apply(&fx.paths, &forged, &Hooks::default()).unwrap_err();
    assert!(matches!(err, WriteError::Denied(_)), "{err:?}");
    assert_eq!(fs::read(&cred).unwrap(), secret);
}

/// Something changes the file between the write and the final check: the
/// write is undone.
#[test]
fn a_failed_check_after_writing_puts_everything_back() {
    let fx = fixture::build();
    let before = tree(&fx.home);
    let p = plan(&fx.paths, Kind::Skill, "linked-skill", false, None).unwrap();
    let original_jsonc = fs::read(&fx.paths.opencode_configs()[1]).unwrap();
    let hooks = Hooks {
        after_write: Some(Box::new(move |path: &Path| {
            // Someone puts the old file back right after acm wrote it.
            if path.ends_with("opencode.jsonc") {
                fs::write(path, &original_jsonc).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert!(matches!(err, WriteError::Verify(_)), "{err:?}");
    assert_eq!(tree(&fx.home), before, "every file is back");
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "rolledBack");
}

/// Another program writes its own content right after acm: the check fails,
/// acm's other writes are put back, and that file keeps the other program's
/// content (never overwritten); the error points at the backup.
#[test]
fn a_foreign_change_found_after_writing_is_left_alone() {
    let fx = fixture::build();
    let before = tree(&fx.home);
    let jsonc = fx.paths.opencode_configs()[1].clone();
    let p = plan(&fx.paths, Kind::Skill, "linked-skill", false, None).unwrap();
    let theirs = format!(
        "{}\n// changed behind acm's back\n",
        fs::read_to_string(&jsonc).unwrap()
    );
    let theirs_hook = theirs.clone();
    let hooks = Hooks {
        after_write: Some(Box::new(move |path: &Path| {
            if path.ends_with("opencode.jsonc") {
                fs::write(path, &theirs_hook).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert_eq!(err.code(), "rollback_failed", "{err:?}");
    let text = err.to_string();
    assert!(
        text.contains(&format!("~/.acm/backups/{}", p.backup_id)),
        "{text}"
    );
    assert!(text.contains("書いた後の確認"), "{text}");
    // Which path was left, in `~` form (no personal absolute path).
    assert!(text.contains("~/.config/opencode/opencode.jsonc"), "{text}");
    let home = fx.home.to_string_lossy().replace('\\', "/");
    assert!(
        !text.contains(&home) && !text.contains(&*fx.home.to_string_lossy()),
        "{text}"
    );
    assert_eq!(
        fs::read_to_string(&jsonc).unwrap(),
        theirs,
        "their content stays"
    );
    let after = tree(&fx.home);
    for (path, bytes) in &before {
        if *path != jsonc {
            assert_eq!(after.get(path), Some(bytes), "{path:?} back");
        }
    }
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "failed");
}

/// A folder on the way is a junction: acm does not write through it.
#[test]
fn nothing_is_written_through_a_link() {
    let fx = fixture::build();
    let real = fx.home.join("dotfiles/copilot-agents");
    fs::create_dir_all(&real).unwrap();
    let agents = fx.paths.copilot_agents();
    for e in fs::read_dir(&agents).unwrap().flatten() {
        fs::copy(e.path(), real.join(e.file_name())).unwrap();
    }
    fs::remove_dir_all(&agents).unwrap();
    junction::create(&real, &agents).unwrap();
    let inside = tree(&real);
    let err = plan(&fx.paths, Kind::Agent, "cop-agent", false, None).unwrap_err();
    assert_eq!(err.code(), "link", "{err}");
    assert_eq!(tree(&real), inside);
}

/// A link is removed as a link and made again as the same kind of link
/// with the same target; the target's files never change.
#[test]
fn links_are_removed_and_recreated_as_links() {
    let fx = fixture::build();
    let link = fx.home.join(".copilot/skills/linked-skill");
    let target = fs::read_link(&link).unwrap();
    let target_files = tree(&target);
    assert!(!target_files.is_empty());
    let guard = acm_core::safefs::SafeFs::new(&fx.paths);
    let snap = engine::snap_of(&fx.paths, &guard, &link).unwrap();
    assert_eq!(
        snap,
        Snap::Link {
            target: target.clone(),
            kind: LinkKind::Junction
        }
    );
    let p = Plan::new(
        PlanKind::Toggle,
        Text::verbatim("unlink"),
        None,
        Some(false),
        vec![Change {
            path: link.clone(),
            before: snap.clone(),
            after: Snap::Absent,
            format: Format::Raw,
            role: Role::File,
            summary: None,
            warning: None,
        }],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    engine::apply(&fx.paths, &p, &Hooks::default()).unwrap();
    assert!(fs::symlink_metadata(&link).is_err(), "the link is gone");
    assert_eq!(tree(&target), target_files, "its target is untouched");
    let back = engine::plan_restore(&fx.paths, &p.backup_id).unwrap();
    engine::apply(&fx.paths, &back, &Hooks::default()).unwrap();
    assert_eq!(engine::snap_of(&fx.paths, &guard, &link).unwrap(), snap);
    assert!(junction::exists(&link).unwrap());
    assert_eq!(tree(&target), target_files);
}

/// No value that must stay hidden reaches the confirmation screen.
#[test]
fn plan_views_never_show_secrets() {
    let fx = fixture::build();
    let mut views = Vec::new();
    for (kind, name) in [
        (Kind::Mcp, "user-srv"),
        (Kind::Mcp, "cop-srv"),
        (Kind::Mcp, "local-http"),
        (Kind::Mcp, "oc-remote"),
        (Kind::Mcp, "cx-http"),
        (Kind::Skill, "linked-skill"),
    ] {
        let p = plan(&fx.paths, kind, name, false, None).unwrap();
        views.push(serde_json::to_string(&display::view(&fx.paths, &p)).unwrap());
        engine::apply(&fx.paths, &p, &Hooks::default()).unwrap();
    }
    // Restoring a backup of ~/.claude.json (account data inside).
    let list = engine::list_backups(&fx.paths);
    for m in &list {
        if let Ok(p) = engine::plan_restore(&fx.paths, &m.id) {
            views.push(serde_json::to_string(&display::view(&fx.paths, &p)).unwrap());
        }
    }
    let all = views.join("\n");
    for s in fixture::SECRETS {
        assert!(!all.contains(s), "{s} leaked: {all}");
    }
    // The change itself is visible.
    assert!(all.contains("mcpServers.user-srv"), "{all}");
    assert!(all.contains("srv.exe"), "{all}");
}

/// Items moved by acm are listed as off (moved), keep their id, and their
/// MCP shape stays masked.
#[test]
fn moved_items_are_listed() {
    let fx = fixture::build();
    let id = find(&scan::scan(&fx.paths), Kind::Mcp, "user-srv")
        .id
        .clone();
    toggle_ok(&fx.paths, Kind::Mcp, "user-srv", false, None);
    toggle_ok(&fx.paths, Kind::Agent, "cop-agent", false, None);
    let r = scan::scan(&fx.paths);
    let m = find(&r, Kind::Mcp, "user-srv");
    assert!(m.stashed);
    assert_eq!(m.id, id);
    assert_eq!(m.enabled, Some(false));
    assert!(m.readers[0].switchable);
    assert_eq!(m.mcp.as_ref().unwrap().command.as_deref(), Some("srv.exe"));
    let a = find(&r, Kind::Agent, "cop-agent");
    assert!(a.stashed);
    assert_eq!(
        a.path.as_deref(),
        Some("~/.copilot/agents/cop-agent.agent.md")
    );
    let text = serde_json::to_string(&r).unwrap();
    for s in fixture::SECRETS {
        assert!(!text.contains(s), "{s} leaked");
    }
    // Planning "off" again has nothing to do.
    assert_eq!(
        plan(&fx.paths, Kind::Mcp, "user-srv", false, None)
            .unwrap_err()
            .code(),
        "nothing_to_do"
    );
    // Put back by hand: the moved one cannot be switched on over it.
    let ledger = fs::read_to_string(fx.paths.ledger_file()).unwrap();
    assert!(ledger.contains("user-srv"));
    let agent = fx.paths.copilot_agents().join("cop-agent.agent.md");
    fs::write(&agent, "---\ndescription: again\n---\n").unwrap();
    let r = scan::scan(&fx.paths);
    let moved = r
        .assets
        .iter()
        .find(|x| x.stashed && x.name == "cop-agent")
        .unwrap();
    assert!(!moved.readers[0].switchable);
}

#[test]
fn switches_that_do_not_exist_are_refused() {
    let fx = fixture::build();
    for (kind, name, on, code) in [
        (Kind::Skill, "dsh-skill", false, "not_switchable"),
        (Kind::Plugin, "demo", false, "not_switchable"),
        (Kind::Mcp, "vs-http", false, "not_switchable"),
        (Kind::Agent, "oc-mode", true, "not_switchable"),
        (Kind::Plugin, "cx-orphan", false, "not_switchable"),
        (Kind::Skill, "cx-skill-off", false, "nothing_to_do"),
    ] {
        let err = plan(&fx.paths, kind, name, on, None).unwrap_err();
        assert_eq!(err.code(), code, "{kind:?} {name}: {err}");
    }
}

/// Switching on removes acm's own rule and adds an explicit one only when
/// another rule still keeps it off.
#[test]
fn rules_written_by_others_are_respected() {
    let fx = fixture::build();
    // Codex: a rule that only switches the skill off is that skill's
    // "off" mark, whoever wrote it: switching on removes it.
    let toml = fx.paths.codex_config();
    let original = fs::read_to_string(&toml).unwrap();
    toggle_ok(&fx.paths, Kind::Skill, "cx-skill-off", true, None);
    let text = fs::read_to_string(&toml).unwrap();
    assert_eq!(
        text,
        original.replace(
            "\n[[skills.config]]\nname = \"cx-skill-off\"\nenabled = false\n",
            ""
        )
    );
    // A rule by path is someone else's: it stays, and a later rule by name
    // switches the skill on.
    let md = fx.home.join(".codex/skills/cx-skill/SKILL.md");
    let with_path = format!(
        "{text}\n[[skills.config]]\npath = '{}'\nenabled = false\n",
        md.display()
    );
    fs::write(&toml, &with_path).unwrap();
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "cx-skill"), HarnessId::Codex),
        Some(false)
    );
    toggle_ok(&fx.paths, Kind::Skill, "cx-skill", true, None);
    let text = fs::read_to_string(&toml).unwrap();
    assert!(text.starts_with(&with_path), "{text}");
    assert!(
        text.ends_with("[[skills.config]]\nname = \"cx-skill\"\nenabled = true\n"),
        "{text}"
    );
    // OpenCode: synced-skill is denied by the user's rule; on = rule removed.
    toggle_ok(&fx.paths, Kind::Skill, "synced-skill", true, None);
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "synced-skill"), HarnessId::Opencode),
        Some(true)
    );
}
