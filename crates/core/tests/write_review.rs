//! Write tests added after the P4a review: line ends and byte order marks,
//! comments, Claude Code's `.mcp.json` servers, roll-back of a half-done
//! write, the checks of a restore, and the rules other people wrote. All in
//! a fake HOME.

mod fixture;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use acm_core::model::{Asset, AssetsResponse, HarnessId, Kind};
use acm_core::paths::Paths;
use acm_core::safefs::SafeFs;
use acm_core::scan;
use acm_core::text::Text;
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

// ---- line ends and byte order marks --------------------------------------------

/// `config.toml` with CRLF and a BOM: both stay, and off → on gives the
/// same bytes back.
#[test]
fn toml_keeps_crlf_and_bom() {
    let fx = fixture::build();
    let file = fx.paths.codex_config();
    let lf = fs::read_to_string(&file).unwrap();
    let original = format!("\u{feff}{}", lf.replace('\n', "\r\n"));
    fs::write(&file, &original).unwrap();
    for (kind, name) in [
        (Kind::Mcp, "cx-stdio"),
        (Kind::Skill, "cx-skill"),
        (Kind::Plugin, "cx-plugin"),
    ] {
        toggle_ok(&fx.paths, kind, name, false, Some(HarnessId::Codex));
        let mid = fs::read(&file).unwrap();
        assert!(mid.starts_with("\u{feff}".as_bytes()), "{name}: BOM kept");
        let text = String::from_utf8(mid).unwrap();
        assert_eq!(
            text.matches('\n').count(),
            text.matches("\r\n").count(),
            "{name}: only CRLF"
        );
        toggle_ok(&fx.paths, kind, name, true, Some(HarnessId::Codex));
        assert_eq!(fs::read_to_string(&file).unwrap(), original, "{name}");
    }
    // Mixed line ends cannot be kept: no plan.
    fs::write(&file, original.replacen("\r\n", "\n", 1)).unwrap();
    let err = plan(&fx.paths, Kind::Mcp, "cx-stdio", false, None).unwrap_err();
    assert_eq!(err.code(), "not_switchable", "{err}");
    assert!(err.to_string().contains("改行コード"), "{err}");
}

/// A plain JSON file the scan cannot read (here: a byte order mark) gets no
/// plan either.
#[test]
fn json_the_scan_cannot_read_is_not_switched() {
    let fx = fixture::build();
    let file = fx.paths.copilot_settings();
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("\u{feff}{text}")).unwrap();
    let r = scan::scan(&fx.paths);
    assert!(
        r.harnesses[HarnessId::Copilot.index()]
            .errors
            .iter()
            .any(|e| e.ja().contains("settings.json")),
        "the scan cannot read it"
    );
    let err = plan(&fx.paths, Kind::Skill, "cop-only", false, None).unwrap_err();
    assert_eq!(err.code(), "parse", "{err}");
    assert!(err.to_string().contains("読めないので"), "{err}");
    // A comment in a plain JSON file: the same.
    fs::write(&file, format!("// note\n{text}")).unwrap();
    let err = plan(&fx.paths, Kind::Skill, "cop-only", false, None).unwrap_err();
    assert_eq!(err.code(), "parse", "{err}");
}

// ---- comments ----------------------------------------------------------------------

/// Review finding: switching `synced-skill` on in OpenCode took the comment
/// of the rule above it.
#[test]
fn jsonc_comments_of_neighbours_stay() {
    let fx = fixture::build();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    toggle_ok(&fx.paths, Kind::Skill, "synced-skill", true, None);
    let text = fs::read_to_string(&jsonc).unwrap();
    for c in [
        "/* hidden from OpenCode only */",
        "// global config",
        "\"real-skill\": \"deny\",",
    ] {
        assert!(text.contains(c), "{c} lost:\n{text}");
    }
    assert!(!text.contains("synced-skill"), "{text}");
}

/// Comments in `config.toml` stay through every Codex switch.
#[test]
fn toml_comments_stay() {
    let fx = fixture::build();
    let file = fx.paths.codex_config();
    let original = fs::read_to_string(&file).unwrap();
    let comments: Vec<&str> = original
        .lines()
        .filter_map(|l| l.find('#').map(|i| &l[i..]))
        .collect();
    assert!(comments.len() >= 3, "{comments:?}");
    for (kind, name, on) in [
        (Kind::Mcp, "cx-stdio", false),
        (Kind::Mcp, "cx-off", true),
        (Kind::Skill, "cx-skill", false),
        (Kind::Skill, "cx-skill-off", true),
        (Kind::Plugin, "cx-plugin", false),
    ] {
        toggle_ok(&fx.paths, kind, name, on, None);
        let text = fs::read_to_string(&file).unwrap();
        for c in &comments {
            assert!(text.contains(c), "{name}: {c} lost:\n{text}");
        }
    }
}

/// `enabled = false # note` stays a line with its comment; a rule with a
/// comment is kept and only its switch flips.
#[test]
fn toml_switch_lines_with_comments_are_kept() {
    let fx = fixture::build();
    let file = fx.paths.codex_config();
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace(
            "enabled = false\n\n[plugins.",
            "enabled = false # paused for now\n\n[plugins.",
        )
        .replace(
            "[[skills.config]]\nname = \"cx-skill-off\"",
            "# keep this rule\n[[skills.config]]\nname = \"cx-skill-off\"",
        );
    assert!(text.contains("# paused for now") && text.contains("# keep this rule"));
    fs::write(&file, &text).unwrap();
    toggle_ok(&fx.paths, Kind::Mcp, "cx-off", true, None);
    let on = fs::read_to_string(&file).unwrap();
    assert!(on.contains("enabled = true # paused for now"), "{on}");
    toggle_ok(&fx.paths, Kind::Mcp, "cx-off", false, None);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        text,
        "back byte for byte"
    );

    toggle_ok(&fx.paths, Kind::Skill, "cx-skill-off", true, None);
    let on = fs::read_to_string(&file).unwrap();
    assert!(
        on.contains("# keep this rule\n[[skills.config]]\nname = \"cx-skill-off\"\nenabled = true"),
        "{on}"
    );
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "cx-skill-off"), HarnessId::Codex),
        Some(true)
    );
}

// ---- rules written by others ---------------------------------------------------------

/// A wildcard that still denies the skill: an allow rule by name is added.
#[test]
fn opencode_wildcard_gets_an_allow_rule() {
    let fx = fixture::build();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    let text = fs::read_to_string(&jsonc).unwrap().replace(
        "\"synced-skill\": \"deny\",\n",
        "\"synced-skill\": \"deny\",\n      \"oc-*\": \"deny\",\n",
    );
    fs::write(&jsonc, &text).unwrap();
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "oc-skill"), HarnessId::Opencode),
        Some(false)
    );
    let p = toggle_ok(&fx.paths, Kind::Skill, "oc-skill", true, None);
    assert!(
        p.notes.iter().any(|n| n.ja().contains("許可する規則")),
        "{:?}",
        p.notes
    );
    let after = fs::read_to_string(&jsonc).unwrap();
    assert!(after.contains("\"oc-*\": \"deny\""), "the wildcard stays");
    assert!(after.contains("\"oc-skill\": \"allow\""), "{after}");
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "oc-skill"), HarnessId::Opencode),
        Some(true)
    );
}

/// OpenCode V1: the last matching rule wins, so the deny rule moves to the
/// end; the old `ask` is reported.
#[test]
fn opencode_rule_moves_to_the_end() {
    let fx = fixture::build();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    let text = fs::read_to_string(&jsonc).unwrap().replace(
        "\"*\": \"allow\",\n      \"real-skill\"",
        "\"*\": \"allow\",\n      \"oc-skill\": \"ask\",\n      \"oc-*\": \"allow\",\n      \"real-skill\"",
    );
    assert!(text.contains("\"oc-skill\": \"ask\""));
    fs::write(&jsonc, &text).unwrap();
    let p = toggle_ok(&fx.paths, Kind::Skill, "oc-skill", false, None);
    assert!(
        p.notes.iter().any(|n| n.ja().contains("「ask」")),
        "{:?}",
        p.notes
    );
    let after = fs::read_to_string(&jsonc).unwrap();
    let deny = after.find("\"oc-skill\": \"deny\"").expect("deny rule");
    assert!(deny > after.find("\"oc-*\": \"allow\"").unwrap(), "{after}");
    assert!(!after.contains("\"oc-skill\": \"ask\""));
    let r = scan::scan(&fx.paths);
    assert_eq!(
        state_in(find(&r, Kind::Skill, "oc-skill"), HarnessId::Opencode),
        Some(false)
    );
}

/// A Codex rule with more than `name` and `enabled` is someone else's: it
/// stays, and a later rule switches the skill on.
#[test]
fn codex_rules_with_other_keys_stay() {
    let fx = fixture::build();
    let file = fx.paths.codex_config();
    let md = fx.home.join(".codex/skills/cx-skill/SKILL.md");
    let rule = format!(
        "\n[[skills.config]]\nname = \"cx-skill\"\npath = '{}'\nenabled = false\n",
        md.display()
    );
    let text = format!("{}{rule}", fs::read_to_string(&file).unwrap());
    fs::write(&file, &text).unwrap();
    toggle_ok(&fx.paths, Kind::Skill, "cx-skill", true, None);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.contains(&rule), "the rule stays:\n{after}");
    assert!(
        after.ends_with("[[skills.config]]\nname = \"cx-skill\"\nenabled = true\n"),
        "{after}"
    );
}

// ---- Claude Code's .mcp.json servers ----------------------------------------------------

/// `.mcp.json` servers are switched with `/mcp`'s own list
/// (`projects[<path>].disabledMcpServers`), not the older field.
#[test]
fn mcp_json_servers_use_disabled_mcp_servers() {
    let fx = fixture::build();
    let file = fx.paths.claude_json();
    let original = fs::read(&file).unwrap();
    toggle_ok(&fx.paths, Kind::Mcp, "proj-sse", false, None);
    let v: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let project = v["projects"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(k, _)| !k.starts_with("relative"))
        .unwrap()
        .1;
    assert_eq!(
        project["disabledMcpServers"],
        serde_json::json!(["local-off", "proj-sse"])
    );
    assert_eq!(
        project["disabledMcpjsonServers"],
        serde_json::json!(["rejected"])
    );
    let r = scan::scan(&fx.paths);
    assert_eq!(find(&r, Kind::Mcp, "proj-sse").enabled, Some(false));
    toggle_ok(&fx.paths, Kind::Mcp, "proj-sse", true, None);
    assert_eq!(fs::read(&file).unwrap(), original);
}

/// A server rejected in the project's own settings (or the older field in
/// `~/.claude.json`) is off and cannot be switched by acm.
#[test]
fn mcp_json_servers_rejected_by_the_project_are_read_only() {
    let fx = fixture::build();
    let local = fx.home.join("proj/.claude/settings.local.json");
    fixture::write(
        &local,
        r#"{"disabledMcpjsonServers":["pending"],"enabledMcpjsonServers":["settings-approved"]}"#,
    );
    let before = fs::read(&local).unwrap();
    let r = scan::scan(&fx.paths);
    let pending = find(&r, Kind::Mcp, "pending");
    assert_eq!(pending.enabled, Some(false));
    assert!(!pending.readers[0].switchable);
    let why = pending.readers[0].reason.as_ref().unwrap().ja();
    assert!(why.contains("プロジェクトの設定"), "{why}");
    assert!(why.contains("settings.local.json"), "{why}");
    let legacy = find(&r, Kind::Mcp, "rejected");
    assert!(!legacy.readers[0].switchable);
    assert!(
        legacy.readers[0]
            .reason
            .as_ref()
            .unwrap()
            .ja()
            .contains("旧形式")
    );
    for name in ["pending", "rejected"] {
        let err = plan(&fx.paths, Kind::Mcp, name, true, None).unwrap_err();
        assert_eq!(err.code(), "not_switchable", "{name}: {err}");
    }
    assert_eq!(fs::read(&local).unwrap(), before, "project file untouched");
}

// ---- engine: half-done writes ------------------------------------------------------------

/// A plan of two paths: a settings file and a junction moved to a new target.
fn two_path_plan(fx: &fixture::Fixture) -> (Plan, PathBuf, Vec<u8>, PathBuf, PathBuf) {
    let settings = fx.paths.claude_settings();
    let before = fs::read(&settings).unwrap();
    let link = fx.home.join(".copilot/skills/linked-skill");
    let target = fs::read_link(&link).unwrap();
    let other = fx.home.join("elsewhere");
    fs::create_dir_all(&other).unwrap();
    let p = Plan::new(
        PlanKind::Toggle,
        Text::verbatim("two paths"),
        None,
        Some(false),
        vec![
            Change {
                path: settings.clone(),
                before: Snap::File(before.clone()),
                after: Snap::File(b"{}".to_vec()),
                format: Format::Json,
                role: Role::Config,
                summary: None,
                warning: None,
            },
            Change {
                path: link.clone(),
                before: Snap::Link {
                    target: target.clone(),
                    kind: LinkKind::Junction,
                },
                after: Snap::Link {
                    target: other,
                    kind: LinkKind::Junction,
                },
                format: Format::Raw,
                role: Role::File,
                summary: None,
                warning: None,
            },
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    (p, settings, before, link, target)
}

/// The link creation fails half way: the path that failed is put back too.
#[test]
fn a_failed_link_is_put_back() {
    let fx = fixture::build();
    let (p, settings, before, link, target) = two_path_plan(&fx);
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let failing = link.clone();
    let hooks = Hooks {
        // Only the first attempt on the link fails.
        fail_put: Some(Box::new(move |path: &Path| {
            path == failing && seen.fetch_add(1, Ordering::SeqCst) == 0
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert!(matches!(err, WriteError::Io(_)), "{err:?}");
    assert_eq!(fs::read(&settings).unwrap(), before, "first path back");
    assert_eq!(fs::read_link(&link).unwrap(), target, "failed path back");
    assert!(junction::exists(&link).unwrap());
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "rolledBack");
}

/// Putting back fails too: the manifest says so and the error points at the
/// backup, without claiming that everything was put back.
#[test]
fn a_failed_roll_back_is_reported() {
    let fx = fixture::build();
    let (p, _, _, link, _) = two_path_plan(&fx);
    let failing = link.clone();
    let hooks = Hooks {
        fail_put: Some(Box::new(move |path: &Path| path == failing)),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert_eq!(err.code(), "rollback_failed", "{err:?}");
    let text = err.to_string();
    assert!(
        text.contains(&format!("~/.acm/backups/{}", p.backup_id)),
        "{text}"
    );
    assert!(!text.contains("元に戻しました"), "{text}");
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "failed");
}

/// Another program writes a file between the first re-read and the swap:
/// its change stays, and the paths already written are put back.
#[test]
fn the_last_look_before_the_swap_stops_the_write() {
    let fx = fixture::build();
    let before = {
        let mut t = Vec::new();
        for p in [
            fx.paths.claude_settings(),
            fx.paths.copilot_settings(),
            fx.paths.codex_config(),
        ] {
            t.push((p.clone(), fs::read(&p).unwrap()));
        }
        t
    };
    let p = plan(&fx.paths, Kind::Skill, "linked-skill", false, None).unwrap();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    let theirs = format!(
        "{}\n// written by another program\n",
        fs::read_to_string(&jsonc).unwrap()
    );
    let theirs_hook = theirs.clone();
    let target = jsonc.clone();
    let hooks = Hooks {
        before_put: Some(Box::new(move |path: &Path| {
            if path == target {
                fs::write(path, &theirs_hook).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert!(matches!(err, WriteError::Stale(_)), "{err:?}");
    assert_eq!(
        fs::read_to_string(&jsonc).unwrap(),
        theirs,
        "their change stays"
    );
    for (path, bytes) in before {
        assert_eq!(fs::read(&path).unwrap(), bytes, "{path:?} back");
    }
}

/// Review finding: another program opens a file without sharing before the
/// last look (so it cannot be read), then writes its own content before acm
/// puts things back. acm never touched that file, so it is not overwritten;
/// the paths acm did write are put back.
#[test]
fn a_path_that_could_not_be_read_is_not_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Mutex;
    let fx = fixture::build();
    let claude = fx.paths.claude_settings();
    let claude_before = fs::read(&claude).unwrap();
    let copilot = fx.paths.copilot_settings();
    let p = plan(&fx.paths, Kind::Skill, "real-skill", false, None).unwrap();
    let files: Vec<&Path> = p.changes.iter().map(|c| c.path.as_path()).collect();
    assert_eq!(
        files,
        [claude.as_path(), copilot.as_path()],
        "two files, Copilot second"
    );
    let held: Arc<Mutex<Option<fs::File>>> = Arc::new(Mutex::new(None));
    let theirs = b"{\"theirs\": true}\n".to_vec();
    let (hold, release) = (held.clone(), held.clone());
    let (target, write_to, content) = (copilot.clone(), copilot.clone(), theirs.clone());
    let hooks = Hooks {
        before_put: Some(Box::new(move |path: &Path| {
            if path == target {
                let f = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .share_mode(0)
                    .open(path)
                    .unwrap();
                *hold.lock().unwrap() = Some(f);
            }
        })),
        before_rollback: Some(Box::new(move || {
            release.lock().unwrap().take();
            fs::write(&write_to, &content).unwrap();
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert_eq!(err.code(), "io", "{err:?}");
    assert_eq!(fs::read(&copilot).unwrap(), theirs, "their content stays");
    assert_eq!(
        fs::read(&claude).unwrap(),
        claude_before,
        "acm's write is put back"
    );
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "rolledBack", "nothing acm wrote is left");
}

/// Review finding: the paths that are removed (a file moved aside) or made
/// into a link are looked at once more right before; a file changed after
/// the first check stops the write and keeps its new content.
#[test]
fn a_moved_file_changed_after_the_check_is_kept() {
    let fx = fixture::build();
    let agent = fx.paths.copilot_agents().join("cop-agent.agent.md");
    let p = plan(&fx.paths, Kind::Agent, "cop-agent", false, None).unwrap();
    let stored: Vec<PathBuf> = p
        .changes
        .iter()
        .filter(|c| c.role == Role::Stash)
        .map(|c| c.path.clone())
        .collect();
    assert_eq!(stored.len(), 1);
    let theirs = b"---\ndescription: edited while acm was planning\n---\n".to_vec();
    let (target, content) = (agent.clone(), theirs.clone());
    let hooks = Hooks {
        before_put: Some(Box::new(move |path: &Path| {
            if path == target {
                fs::write(path, &content).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert!(matches!(err, WriteError::Stale(_)), "{err:?}");
    assert_eq!(
        fs::read(&agent).unwrap(),
        theirs,
        "the new content stays in place"
    );
    assert!(!stored[0].exists(), "acm's copy is taken back");
    assert!(!fx.paths.ledger_file().exists(), "nothing recorded");
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "rolledBack");
}

/// A link is not made over something that appeared at its place after the
/// first check.
#[test]
fn a_link_is_not_made_over_a_new_file() {
    let fx = fixture::build();
    let link = fx.home.join(".copilot/skills/linked-skill");
    let target = fs::read_link(&link).unwrap();
    let p = Plan::new(
        PlanKind::Toggle,
        Text::verbatim("link"),
        None,
        Some(true),
        vec![Change {
            path: link.clone(),
            before: Snap::Absent,
            after: Snap::Link {
                target,
                kind: LinkKind::Junction,
            },
            format: Format::Raw,
            role: Role::File,
            summary: None,
            warning: None,
        }],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    fs::remove_dir(&link).unwrap();
    let theirs = b"made by another program".to_vec();
    let (at, content) = (link.clone(), theirs.clone());
    let hooks = Hooks {
        before_put: Some(Box::new(move |path: &Path| {
            if path == at {
                fs::write(path, &content).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert!(matches!(err, WriteError::Stale(_)), "{err:?}");
    assert_eq!(fs::read(&link).unwrap(), theirs, "their file stays");
}

/// Putting a path back looks at it once more right before writing: a file
/// that another program wrote in between is left alone and named.
#[test]
fn the_restore_rechecks_right_before_writing() {
    let fx = fixture::build();
    let claude = fx.paths.claude_settings();
    let jsonc = fx.paths.opencode_configs()[1].clone();
    let p = plan(&fx.paths, Kind::Skill, "linked-skill", false, None).unwrap();
    assert!(p.changes.iter().any(|c| c.path == claude));
    let original_jsonc = fs::read(&jsonc).unwrap();
    let theirs = b"{\"theirs\": true}\n".to_vec();
    let (target, content) = (claude.clone(), theirs.clone());
    let hooks = Hooks {
        // The check after writing fails (OpenCode's file is put back by
        // someone), so acm starts to put the others back...
        after_write: Some(Box::new(move |path: &Path| {
            if path.ends_with("opencode.jsonc") {
                fs::write(path, &original_jsonc).unwrap();
            }
        })),
        // ...and another program writes Claude's settings in between.
        before_restore: Some(Box::new(move |path: &Path| {
            if path == target {
                fs::write(path, &content).unwrap();
            }
        })),
        ..Hooks::default()
    };
    let err = engine::apply(&fx.paths, &p, &hooks).unwrap_err();
    assert_eq!(err.code(), "rollback_failed", "{err:?}");
    let text = err.to_string();
    assert!(text.contains("~/.claude/settings.json"), "{text}");
    assert_eq!(fs::read(&claude).unwrap(), theirs, "their content stays");
    let m = engine::read_backup(&fx.paths, &p.backup_id).unwrap();
    assert_eq!(m.status, "failed");
}

/// The file to rewrite is itself a link (a junction here): nothing is
/// written, at plan time and at apply time.
#[test]
fn a_link_in_place_of_the_file_stops_the_write() {
    let fx = fixture::build();
    let settings = fx.paths.copilot_settings();
    let bytes = fs::read(&settings).unwrap();
    let real = fx.home.join("dotfiles/copilot-settings");
    fs::create_dir_all(&real).unwrap();
    fs::remove_file(&settings).unwrap();
    junction::create(&real, &settings).unwrap();
    let err = plan(&fx.paths, Kind::Skill, "cop-only", false, None).unwrap_err();
    assert_eq!(err.code(), "link", "{err}");
    let forged = Plan::new(
        PlanKind::Toggle,
        Text::verbatim("forged"),
        None,
        Some(false),
        vec![Change {
            path: settings.clone(),
            before: Snap::File(bytes),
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
    assert_eq!(err.code(), "link", "{err:?}");
    assert!(junction::exists(&settings).unwrap(), "the link stays");
    assert_eq!(
        fs::read_dir(&real).unwrap().count(),
        0,
        "nothing written through it"
    );
}

// ---- checks of a restore -------------------------------------------------------------

/// A real backup of one toggle, and the path of its manifest.
fn one_backup(fx: &fixture::Fixture) -> (Plan, PathBuf) {
    let p = toggle_ok(&fx.paths, Kind::Skill, "cop-only", false, None);
    let manifest = fx
        .paths
        .backups_dir()
        .join(&p.backup_id)
        .join("manifest.json");
    (p, manifest)
}

fn edit_manifest(path: &Path, f: impl FnOnce(&mut serde_json::Value)) {
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    f(&mut v);
    fs::write(path, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
}

/// Backup ids are folder names of the backups folder, nothing else.
#[test]
fn restore_takes_only_backup_ids() {
    let fx = fixture::build();
    let (p, manifest) = one_backup(&fx);
    // A copy of a valid backup outside the backups folder.
    let evil = fx.paths.state_dir().join("evil");
    fs::create_dir_all(&evil).unwrap();
    for e in fs::read_dir(manifest.parent().unwrap()).unwrap().flatten() {
        fs::copy(e.path(), evil.join(e.file_name())).unwrap();
    }
    for id in [
        "../evil",
        "..\\evil",
        "evil",
        &format!("{}/../../evil", p.backup_id),
    ] {
        assert!(engine::read_backup(&fx.paths, id).is_none(), "{id}");
        assert!(engine::plan_restore(&fx.paths, id).is_err(), "{id}");
    }
    // A folder with any other name is not listed.
    let odd = fx.paths.backups_dir().join("not-a-backup");
    fs::create_dir_all(&odd).unwrap();
    fs::copy(&manifest, odd.join("manifest.json")).unwrap();
    let ids: Vec<String> = engine::list_backups(&fx.paths)
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, std::slice::from_ref(&p.backup_id));
}

/// The copy named in the manifest must be a plain file of that backup.
#[test]
fn restore_reads_only_its_own_copies() {
    let fx = fixture::build();
    let (p, manifest) = one_backup(&fx);
    let dir = manifest.parent().unwrap().to_path_buf();
    // The same bytes outside the backup: a matching digest is not enough.
    let blob = dir.join("0.bin");
    let outside = fx.paths.state_dir().join("outside.bin");
    fs::copy(&blob, &outside).unwrap();
    for bad in ["../../outside.bin", "..\\..\\outside.bin", "C:outside.bin"] {
        edit_manifest(&manifest, |v| {
            v["entries"][0]["blob"] = serde_json::json!(bad)
        });
        let err = engine::plan_restore(&fx.paths, &p.backup_id).unwrap_err();
        assert!(err.to_string().contains("壊れています"), "{bad}: {err}");
    }
}

/// The paths in a manifest go through the same checks as any write.
#[test]
fn restore_checks_every_path() {
    let fx = fixture::build();
    let (p, manifest) = one_backup(&fx);
    // A credential-like file that does not exist yet.
    let env = fx.home.join("proj/.env.local");
    edit_manifest(&manifest, |v| {
        v["entries"][0]["path"] = serde_json::json!(env);
    });
    let err = engine::plan_restore(&fx.paths, &p.backup_id).unwrap_err();
    assert_eq!(err.code(), "denied", "{err}");
    assert!(!env.exists());
    // A path through a junction.
    let jn = fx.home.join("jn");
    junction::create(fx.paths.copilot_settings().parent().unwrap(), &jn).unwrap();
    edit_manifest(&manifest, |v| {
        v["entries"][0]["path"] = serde_json::json!(jn.join("settings.json"));
    });
    let err = engine::plan_restore(&fx.paths, &p.backup_id).unwrap_err();
    assert_eq!(err.code(), "link", "{err}");
    // A credential file.
    edit_manifest(&manifest, |v| {
        v["entries"][0]["path"] = serde_json::json!(fx.paths.claude_credentials());
    });
    let err = engine::plan_restore(&fx.paths, &p.backup_id).unwrap_err();
    assert_eq!(err.code(), "denied", "{err}");
    let guard = SafeFs::new(&fx.paths);
    assert!(guard.is_denied(&fx.paths.claude_credentials()));
}
