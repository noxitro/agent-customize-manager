//! How the scan decides the update method of each asset (P5), from the
//! files alone, and how the stored checks are laid over the list
//! (`updates.json`). Nothing here uses the network or starts a program:
//! the git working trees are made of text files, and git is "found" as an
//! empty `git.exe` that nobody runs.

mod fixture;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use acm_core::model::{
    Asset, AssetsResponse, Kind, SourceKind, UpdateInfo, UpdateMethod, UpdateState,
};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::scan::util::iso8601;
use acm_core::update::names;
use acm_core::update::state::{self, Store};
use fixture::write;
use serde_json::json;

fn find<'a>(r: &'a AssetsResponse, kind: Kind, name: &str) -> &'a Asset {
    r.assets
        .iter()
        .find(|a| a.kind == kind && a.name == name)
        .unwrap_or_else(|| panic!("{kind:?} {name} missing"))
}

fn info(a: &Asset) -> &UpdateInfo {
    a.update_info
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no update info", a.name))
}

fn reason(a: &Asset) -> String {
    info(a)
        .reason
        .as_ref()
        .map(|t| t.ja().to_string())
        .unwrap_or_default()
}

const HEAD_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NEW_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A git working tree made of text files only: `HEAD` on `main`, a loose
/// ref and a remote.
fn fake_repo(top: &Path, url: &str) {
    write(&top.join(".git/HEAD"), "ref: refs/heads/main\n");
    write(&top.join(".git/refs/heads/main"), &format!("{HEAD_SHA}\n"));
    write(
        &top.join(".git/config"),
        &format!(
            "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch \"main\"]\n\tremote = origin\n\tmerge = refs/heads/main\n"
        ),
    );
}

fn skill(dir: &Path, name: &str) {
    write(
        &dir.join("SKILL.md"),
        &format!("---\nname: {name}\ndescription: {name} in a working tree\n---\n"),
    );
}

/// The fixture's paths with git "found" (an empty `git.exe`).
fn with_git(fx: &fixture::Fixture) -> Paths {
    let bin = fx.home.parent().unwrap().join("bin");
    write(&bin.join("git.exe"), "");
    fx.paths.clone().with_cli_path(bin.into_os_string())
}

/// A skill of a working tree inside the fake home, read by Claude Code
/// through a junction.
fn linked_repo_skill(fx: &fixture::Fixture, name: &str, url: &str) -> PathBuf {
    let top = fx.home.join("repos").join("tools");
    if !top.join(".git").exists() {
        fake_repo(&top, url);
    }
    let dir = top.join("skills").join(name);
    skill(&dir, name);
    junction::create(&dir, fx.home.join(".claude/skills").join(name)).unwrap();
    top
}

// ---- the fixture ------------------------------------------------------------------

/// The nine assets the scan used to list as "unchecked", and the new lock
/// entries of the fixture, get their method and reason.
#[test]
fn methods_of_the_fixture() {
    let fx = fixture::build();
    let r = scan::scan(&fx.paths);

    let linked = find(&r, Kind::Skill, "linked-skill");
    let i = info(linked);
    assert_eq!(i.method, Some(UpdateMethod::SkillLock));
    assert!(i.can_check && i.can_apply, "{i:?}");
    assert_eq!(i.current.as_deref(), Some("0123456"));
    assert_eq!(i.origin.as_deref(), Some("owner/repo"));
    assert_eq!(i.path_in_repo.as_deref(), Some("skills/linked-skill"));
    assert_eq!(i.git_ref.as_deref(), Some("main"));
    assert_eq!(i.manual, None);
    assert_eq!(
        i.network.as_ref().unwrap().en(),
        "acm asks GitHub (api.github.com) once"
    );
    assert_eq!(linked.update, UpdateState::Unchecked);
    assert_eq!(linked.checked_at, None);
    // Read by Claude through a junction, but no working tree above it.
    assert_eq!(linked.upd.git, None);
    let lock = linked.upd.lock.as_ref().unwrap();
    assert_eq!(lock.key, "linked-skill");
    assert_eq!(lock.version, Some(3));
    assert_eq!(
        lock.commit.as_deref(),
        Some("89abcdef0123456789abcdef0123456789abcdef")
    );
    assert!(names::same(
        &lock.folder,
        &fx.home.join(".agents/skills/linked-skill")
    ));
    assert!(names::same(
        &lock.file,
        &fx.home.join(".agents/.skill-lock.json")
    ));

    let env = find(&r, Kind::Skill, "env-skill");
    assert!(info(env).can_check && info(env).can_apply);

    for (name, why) in [
        (
            "aliased-skill",
            "別名で入れた skill のため、acm では更新できません",
        ),
        (
            "copied-skill",
            "skills ツールが写しとして入れたもの(installMode が copy)のため、acm では更新できません",
        ),
    ] {
        let a = find(&r, Kind::Skill, name);
        assert!(info(a).can_check && !info(a).can_apply, "{name}");
        assert_eq!(reason(a), why, "{name}");
        assert_eq!(
            info(a).manual.as_deref(),
            Some(format!("npx skills update {name} -g").as_str())
        );
        assert_eq!(a.update, UpdateState::Unchecked);
    }
    let root = find(&r, Kind::Skill, "root-skill");
    assert!(!info(root).can_check);
    assert!(reason(root).contains("一番上"), "{}", reason(root));

    // Not from GitHub (also without `sourceType`): no source to show.
    for name in ["local-skill", "untyped-skill"] {
        let a = find(&r, Kind::Skill, name);
        assert_eq!(a.source.kind, SourceKind::Manual, "{name}");
        assert_eq!(a.update, UpdateState::Unknown, "{name}");
        assert!(!info(a).can_check);
        assert_eq!(
            info(a).reason.as_ref().unwrap().en(),
            "acm does not check it because the skills tool did not install it from GitHub"
        );
    }

    // Plugins: the installed version; acm leaves the update to the CLI.
    let demo = find(&r, Kind::Plugin, "demo");
    let i = info(demo);
    assert_eq!(i.method, Some(UpdateMethod::ClaudePlugin));
    assert!(i.can_check && !i.can_apply);
    assert_eq!(i.current.as_deref(), Some("1.0.0"));
    assert_eq!(
        i.manual.as_deref(),
        Some("claude plugin update demo@market --scope user")
    );
    let p = demo.upd.plugin.as_ref().unwrap();
    assert_eq!(
        p.git_commit_sha.as_deref(),
        Some("fedcba9876543210fedcba9876543210fedcba98")
    );
    let cplug = find(&r, Kind::Plugin, "cplug");
    assert_eq!(info(cplug).method, Some(UpdateMethod::CopilotPlugin));
    assert_eq!(info(cplug).current.as_deref(), Some("0.1.0"));
    assert_eq!(
        info(cplug).manual.as_deref(),
        Some("copilot plugin update cplug@cmarket")
    );
    // Installed without a marketplace: no update source.
    let dplug = find(&r, Kind::Plugin, "dplug");
    assert_eq!(dplug.update, UpdateState::Unknown);
    assert_eq!(dplug.update_info, None);
    for name in ["cx-plugin", "cx-plugin-off", "cx-orphan"] {
        let a = find(&r, Kind::Plugin, name);
        assert_eq!(info(a).method, None, "{name}");
        assert!(!info(a).can_check, "{name}");
        assert_eq!(
            info(a).reason.as_ref().unwrap().en(),
            "Codex’s official CLI has no command to update a single plugin"
        );
    }

    // What comes with a plugin follows it.
    let ps = find(&r, Kind::Skill, "plugin-skill");
    assert_eq!(info(ps).method, Some(UpdateMethod::ViaPlugin));
    assert_eq!(info(ps).parent.as_deref(), Some(demo.id.as_str()));
    assert!(info(ps).can_check && !info(ps).can_apply);
    let cps = find(&r, Kind::Skill, "cx-plugin-skill");
    assert_eq!(
        info(cps).parent.as_deref(),
        Some(find(&r, Kind::Plugin, "cx-plugin").id.as_str())
    );
    assert!(!info(cps).can_check);

    // Unknown sources stay as they were.
    for (kind, name) in [
        (Kind::Skill, "real-skill"),
        (Kind::Mcp, "user-srv"),
        (Kind::Agent, "helper"),
    ] {
        let a = find(&r, kind, name);
        assert_eq!(a.update, UpdateState::Unknown);
        assert_eq!(a.update_info, None);
    }

    let s = r.updates.as_ref().unwrap();
    assert_eq!(s.github_queries, 2, "owner/repo@main and owner/repo@HEAD");
    assert_eq!(s.git_repos, 0);
    assert!(s.failed.is_empty() && s.checked_at.is_none());
}

/// A Copilot plugin from a folder marketplace (`directory`, or the older
/// `local`) is neither checked nor given a command: Copilot's CLI may clear
/// such copies on any command. One from a GitHub marketplace of the same
/// settings still is.
#[test]
fn copilot_plugins_of_directory_marketplaces_are_not_checked() {
    let fx = fixture::build();
    let folder = fx.home.join("mk");
    write(
        &fx.home.join(".copilot/settings.json"),
        &json!({
            "enabledPlugins": {"cplug@cmarket": false},
            "extraKnownMarketplaces": {
                "localmk": {"source": {"source": "directory", "path": folder}},
                "oldmk": {"source": {"source": "local", "path": folder}},
                "cmarket": {"source": {"source": "github", "repo": "o/cmarket"}},
            },
        })
        .to_string(),
    );
    for (mkt, name) in [("localmk", "dirplug"), ("oldmk", "oldplug")] {
        write(
            &fx.home.join(format!(
                ".copilot/installed-plugins/{mkt}/{name}/plugin.json"
            )),
            &format!(r#"{{"name":"{name}","description":"From a folder","version":"1.0.0"}}"#),
        );
    }
    let r = scan::scan(&fx.paths);
    for name in ["dirplug", "oldplug"] {
        let a = find(&r, Kind::Plugin, name);
        let i = info(a);
        assert_eq!(i.method, Some(UpdateMethod::CopilotPlugin), "{name}");
        assert!(!i.can_check && !i.can_apply, "{name}: {i:?}");
        assert_eq!(i.manual, None, "{name}: no command that would clear it");
        assert_eq!(i.network, None, "{name}");
        assert!(
            i.reason
                .as_ref()
                .unwrap()
                .en()
                .contains("directory marketplace"),
            "{name}: {:?}",
            i.reason
        );
        assert_eq!(a.update, UpdateState::Unchecked, "{name}");
    }
    let cplug = find(&r, Kind::Plugin, "cplug");
    assert!(info(cplug).can_check, "{:?}", info(cplug));
    assert_eq!(
        info(cplug).manual.as_deref(),
        Some("copilot plugin update cplug@cmarket")
    );
}

/// The lock file names the skills right in `~/.agents/skills` only, by
/// their key in its own case; keys that are the same once lower-cased are
/// refused (P1-8).
#[test]
fn lock_entries_match_direct_children_only() {
    let fx = fixture::build();
    // A nested folder with the same name as an entry is not that entry.
    skill(
        &fx.home.join(".agents/skills/group/linked-skill"),
        "nested-linked",
    );
    let r = scan::scan(&fx.paths);
    let nested = find(&r, Kind::Skill, "nested-linked");
    assert_eq!(nested.upd.lock, None);
    assert_eq!(nested.source.kind, SourceKind::Manual);
    assert_eq!(nested.update_info, None);

    // Two keys that differ in case only.
    let lock = fx.home.join(".agents/.skill-lock.json");
    let text = fs::read_to_string(&lock).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entry = v["skills"]["env-skill"].clone();
    v["skills"]["ENV-SKILL"] = entry;
    write(&lock, &serde_json::to_string_pretty(&v).unwrap());
    let r = scan::scan(&fx.paths);
    let env = find(&r, Kind::Skill, "env-skill");
    assert_eq!(env.upd.lock, None);
    assert_eq!(env.source.kind, SourceKind::Manual);
    assert!(
        env.warnings
            .iter()
            .any(|w| w.ja().contains("大文字と小文字だけが違う")),
        "{:?}",
        env.warnings
    );
    // The key keeps its own case.
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entry = v["skills"]["env-skill"].take();
    v["skills"].as_object_mut().unwrap().remove("env-skill");
    v["skills"]["Env-Skill"] = entry;
    write(&lock, &serde_json::to_string_pretty(&v).unwrap());
    let r = scan::scan(&fx.paths);
    let env = find(&r, Kind::Skill, "env-skill");
    assert_eq!(env.upd.lock.as_ref().unwrap().key, "Env-Skill");
}

#[test]
fn lock_entries_acm_does_not_check_or_update() {
    let fx = fixture::build();
    let lock = fx.home.join(".agents/.skill-lock.json");
    let base: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&lock).unwrap()).unwrap();
    let with = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut v = base.clone();
        edit(&mut v);
        write(&lock, &serde_json::to_string(&v).unwrap());
        let r = scan::scan(&fx.paths);
        let a = find(&r, Kind::Skill, "env-skill");
        (info(a).can_check, info(a).can_apply, reason(a))
    };
    let (check, _, why) = with(&|v| v["version"] = json!(2));
    assert!(!check);
    assert_eq!(
        why,
        "ロックファイルの版が 3 ではないため、acm では確かめません"
    );
    let (check, _, why) = with(&|v| v["skills"]["env-skill"]["skillFolderHash"] = json!("abc"));
    assert!(!check && why.contains("skillFolderHash"), "{why}");
    let (check, _, why) = with(&|v| v["skills"]["env-skill"]["ref"] = json!("feature/x"));
    assert!(!check && why.contains("ref"), "{why}");
    let (check, _, why) = with(&|v| {
        v["skills"]["env-skill"]
            .as_object_mut()
            .unwrap()
            .remove("skillPath");
    });
    assert!(!check && why.contains("skillPath"), "{why}");
    let (check, _, why) = with(&|v| v["skills"]["env-skill"]["skillPath"] = json!("../x/SKILL.md"));
    assert!(!check && why.contains("../x"), "{why}");
    let (check, _, why) = with(&|v| {
        v["skills"]["env-skill"]["source"] = json!("not a repo");
        v["skills"]["env-skill"]["sourceUrl"] = json!("https://gitlab.com/o/r");
    });
    assert!(!check && why.contains("リポジトリが分からない"), "{why}");
    // The repository from the URL when `source` is not `owner/repo`.
    let (check, _, _) = with(&|v| v["skills"]["env-skill"]["source"] = json!("not a repo"));
    assert!(check);

    write(&lock, &serde_json::to_string(&base).unwrap());
    // A `.git` in the canonical folder.
    write(&fx.home.join(".agents/skills/env-skill/.git/HEAD"), "x\n");
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "env-skill");
    assert!(info(a).can_check && !info(a).can_apply);
    assert!(reason(a).contains(".git"), "{}", reason(a));
    fs::remove_dir_all(fx.home.join(".agents/skills/env-skill/.git")).unwrap();

    // The canonical folder is a junction.
    let elsewhere = fx.home.join("elsewhere/env-skill");
    fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    fs::rename(fx.home.join(".agents/skills/env-skill"), &elsewhere).unwrap();
    junction::create(&elsewhere, fx.home.join(".agents/skills/env-skill")).unwrap();
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "env-skill");
    assert!(info(a).can_check && !info(a).can_apply);
    assert!(reason(a).contains("リンク"), "{}", reason(a));
    assert_eq!(
        info(a).reason.as_ref().unwrap().en(),
        "acm cannot update it because its folder is a link or behind one"
    );

    // Two lock files (the skills tool follows XDG_STATE_HOME).
    let state_home = fx.home.join("xdg-state");
    write(
        &state_home.join("skills/.skill-lock.json"),
        &serde_json::to_string(&base).unwrap(),
    );
    let r = scan::scan(&fx.paths.clone().with_state_home(&state_home));
    let a = find(&r, Kind::Skill, "linked-skill");
    assert!(info(a).can_check && !info(a).can_apply);
    assert!(reason(a).contains("2 か所"), "{}", reason(a));
    assert!(names::same(
        &a.upd.lock.as_ref().unwrap().file,
        &state_home.join("skills/.skill-lock.json")
    ));
}

// ---- git working trees -------------------------------------------------------------

#[test]
fn a_linked_skill_in_a_working_tree() {
    let fx = fixture::build();
    let top = linked_repo_skill(
        &fx,
        "gskill",
        "https://user:SECRET@github.com/owner/tools.git",
    );
    let paths = with_git(&fx);
    let r = scan::scan(&paths);
    let a = find(&r, Kind::Skill, "gskill");
    let g = a.upd.git.as_ref().expect("git facts");
    assert!(names::same(
        &g.toplevel,
        &acm_core::safefs::real_path(&top).unwrap()
    ));
    assert_eq!(g.head.as_deref(), Some(HEAD_SHA));
    assert_eq!(g.branch.as_deref(), Some("main"));
    assert_eq!(a.source.label, "git: github.com/owner/tools");
    let i = info(a);
    assert_eq!(i.method, Some(UpdateMethod::Git));
    // acm updates it itself (P5c): no reason and no command to run.
    assert!(i.can_check && i.can_apply, "{i:?}");
    assert_eq!((&i.reason, &i.manual), (&None, &None), "{i:?}");
    assert_eq!(i.current.as_deref(), Some("aaaaaaa"));
    assert_eq!(i.origin.as_deref(), Some("github.com/owner/tools"));
    assert_eq!(i.git_ref.as_deref(), Some("main"));
    assert_eq!(
        i.network.as_ref().unwrap().en(),
        "git asks github.com (outside acm’s allow list)"
    );
    assert_eq!(r.updates.as_ref().unwrap().git_repos, 1);
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));

    // Without git, acm cannot check it, and a command of git would not run
    // either: none is offered (U-4).
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "gskill");
    assert!(!info(a).can_check && !info(a).can_apply);
    assert_eq!(
        info(a).reason.as_ref().unwrap().en(),
        "acm cannot check it because git was not found"
    );
    assert_eq!(info(a).manual, None);

    // The branch in `packed-refs`.
    fs::remove_file(top.join(".git/refs/heads/main")).unwrap();
    write(
        &top.join(".git/packed-refs"),
        &format!(
            "# pack-refs with: peeled fully-peeled sorted\n{NEW_SHA} refs/heads/main\n^{HEAD_SHA}\n"
        ),
    );
    let r = scan::scan(&paths);
    assert_eq!(
        find(&r, Kind::Skill, "gskill")
            .upd
            .git
            .as_ref()
            .unwrap()
            .head
            .as_deref(),
        Some(NEW_SHA)
    );
}

#[test]
fn working_trees_acm_does_not_check() {
    let fx = fixture::build();
    let top = linked_repo_skill(&fx, "gskill", "git@github.com:owner/tools.git");
    let paths = with_git(&fx);
    // `pull`: the command to run oneself is offered only where `git pull
    // --ff-only` can work (U-4).
    let check = |want: &str, pull: bool| {
        let r = scan::scan(&paths);
        let a = find(&r, Kind::Skill, "gskill");
        assert!(!info(a).can_check, "{want}");
        assert_eq!(info(a).method, Some(UpdateMethod::Git));
        assert!(reason(a).contains(want), "{want}: {}", reason(a));
        assert_eq!(
            info(a).manual.is_some(),
            pull,
            "{want}: {:?}",
            info(a).manual
        );
    };
    // Detached HEAD: a pull stops there, after fetching.
    write(&top.join(".git/HEAD"), &format!("{HEAD_SHA}\n"));
    check("分離 HEAD", false);
    write(&top.join(".git/HEAD"), "ref: refs/heads/main\n");
    // A partial clone (I-1).
    let config = fs::read_to_string(top.join(".git/config")).unwrap();
    write(
        &top.join(".git/config"),
        &format!("{config}\n[remote \"origin\"]\n\tpromisor = true\n"),
    );
    check("部分クローン", true);
    write(&top.join(".git/config"), &config);
    // A reftable repository: no fingerprint.
    write(&top.join(".git/HEAD"), "ref: refs/heads/.invalid\n");
    fs::create_dir_all(top.join(".git/reftable")).unwrap();
    check("reftable", true);
    fs::remove_dir_all(top.join(".git/reftable")).unwrap();
    // A branch with no commit.
    write(&top.join(".git/HEAD"), "ref: refs/heads/none\n");
    check("HEAD を読めない", true);
    // `.git` is a file (a linked worktree or a submodule).
    fs::remove_dir_all(top.join(".git")).unwrap();
    write(
        &top.join(".git"),
        "gitdir: ../elsewhere/.git/worktrees/tools\n",
    );
    check("サブモジュールか worktree", true);
}

/// A working tree that holds where a harness keeps its settings (through
/// a link) is not checked; the same skill in the lock file too has two
/// update sources.
#[test]
fn working_tree_boundaries_and_two_sources() {
    let fx = fixture::build();
    let paths = with_git(&fx);
    let dots = fx.home.join("dots");
    fake_repo(&dots, "https://github.com/owner/dots.git");
    let dir = dots.join("skills/dot-skill");
    skill(&dir, "dot-skill");
    junction::create(&dir, fx.home.join(".claude/skills/dot-skill")).unwrap();
    fs::create_dir_all(dots.join("strata")).unwrap();
    // `~/.strata` is a junction into the working tree.
    fs::rename(
        fx.home.join(".strata"),
        dots.join("strata").join("data-was"),
    )
    .unwrap();
    junction::create(dots.join("strata"), fx.home.join(".strata")).unwrap();
    let r = scan::scan(&paths);
    let a = find(&r, Kind::Skill, "dot-skill");
    assert!(!info(a).can_check);
    assert_eq!(
        info(a).reason.as_ref().unwrap().en(),
        "acm does not check it because its working tree holds a folder that acm or a harness uses (~/dots/strata)"
    );
    // A pull there would rewrite a harness's settings: no command (U-4).
    assert_eq!(info(a).manual, None);

    // A lock-file skill whose canonical folder is a junction into a working
    // tree.
    let fx = fixture::build();
    let paths = with_git(&fx);
    let top = fx.home.join("repos/tools");
    fake_repo(&top, "https://github.com/owner/tools.git");
    let moved = top.join("skills/env-skill");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(fx.home.join(".agents/skills/env-skill"), &moved).unwrap();
    junction::create(&moved, fx.home.join(".agents/skills/env-skill")).unwrap();
    let r = scan::scan(&paths);
    let a = find(&r, Kind::Skill, "env-skill");
    assert!(a.upd.lock.is_some() && a.upd.git.is_some());
    assert_eq!(info(a).method, Some(UpdateMethod::SkillLock));
    assert!(!info(a).can_check);
    assert!(reason(a).contains("更新元が 2 つ"), "{}", reason(a));
    assert_eq!(a.source.label, "owner/repo");
}

/// P0-2: the upward search for `.git` stays inside the test's temporary
/// folder, and so never looks at the real profile (the real home, or a
/// folder between it and the temporary folder), even for a link to a
/// folder in another temporary folder.
#[test]
fn the_git_search_never_reaches_the_real_profile() {
    let fx = fixture::build();
    let tmp = fx.home.parent().unwrap().to_path_buf();
    // A linked skill with no working tree above it, inside the fake home.
    let plain = fx.home.join("plain/deeper/p-skill");
    skill(&plain, "p-skill");
    junction::create(&plain, fx.home.join(".claude/skills/p-skill")).unwrap();
    // One in a working tree.
    linked_repo_skill(&fx, "gskill", "https://github.com/owner/tools.git");
    // One in another temporary folder (beside the fixture's).
    let other = tempfile::tempdir().unwrap();
    let far = other.path().join("far/o-skill");
    skill(&far, "o-skill");
    junction::create(&far, fx.home.join(".claude/skills/o-skill")).unwrap();

    let (r, probes) = scan::scan_recording_git_probes(&fx.paths);
    assert!(find(&r, Kind::Skill, "gskill").upd.git.is_some());
    assert_eq!(find(&r, Kind::Skill, "o-skill").upd.git, None);
    assert!(!probes.is_empty());
    let real = std::env::home_dir().filter(|h| !h.as_os_str().is_empty());
    for p in &probes {
        assert_eq!(p.file_name().unwrap(), ".git");
        let folder = p.parent().unwrap();
        assert!(
            names::inside(&tmp, folder),
            "outside the test folder: {p:?}"
        );
        assert!(
            !names::contains(folder, &fx.home),
            "the fake home or above: {p:?}"
        );
        assert!(
            !names::contains(folder, other.path()),
            "the other folder: {p:?}"
        );
        if let Some(real) = &real {
            assert!(
                !names::contains(folder, real),
                "the real home or above: {p:?}"
            );
        }
    }
    // The fixture's own linked skill: up to `~/.agents`, never `~/.git`.
    let agents = fx.home.join(".agents");
    assert!(probes.iter().any(|p| names::same(p, &agents.join(".git"))));
    assert!(!probes.iter().any(|p| names::same(p, &fx.home.join(".git"))));
    // The same folder is looked at once.
    let mut seen: Vec<String> = probes
        .iter()
        .map(|p| acm_core::safefs::normalize(p))
        .collect();
    let n = seen.len();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), n);
}

// ---- the stored checks ---------------------------------------------------------------

fn ago(secs: u64) -> String {
    iso8601(SystemTime::now() - Duration::from_secs(secs)).unwrap()
}

fn store_file(fx: &fixture::Fixture, v: &serde_json::Value) {
    write(
        &fx.home.join(".acm/cache/updates.json"),
        &serde_json::to_string(v).unwrap(),
    );
}

#[test]
fn stored_checks_are_laid_over_the_list() {
    let fx = fixture::build();
    let r0 = scan::scan(&fx.paths);
    let demo_id = find(&r0, Kind::Plugin, "demo").id.clone();
    let nodesc_id = find(&r0, Kind::Plugin, "nodesc").id.clone();
    let cplug_id = find(&r0, Kind::Plugin, "cplug").id.clone();
    let recent = ago(60);
    let old = ago(3 * 24 * 60 * 60);
    store_file(
        &fx,
        &json!({
            "version": 1,
            "lastFullCheck": recent,
            "github": {"rateLimitedUntil": iso8601(SystemTime::now() + Duration::from_secs(600)).unwrap()},
            "lock": {
                "owner/repo@main": {"checkedAt": recent, "folders": {"Skills/Linked-Skill": NEW_SHA}},
                "owner/repo@HEAD": {"checkedAt": old, "folders": {
                    "skills/env-skill": "4444444444444444444444444444444444444444",
                    "skills/copied-skill": ""
                }, "error": null}
            },
            "plugins": {
                // Claude Code's record is tied to the version and its commit
                // (`plugins::fingerprint`).
                demo_id.clone(): {"checkedAt": recent, "installed": "1.0.0@fedcba9876543210fedcba9876543210fedcba98", "latest": "1.1.0", "basis": "localCopy"},
                nodesc_id.clone(): {"checkedAt": recent, "installed": "1.9.0", "latest": "2.1.0", "basis": "localCopy"},
                cplug_id.clone(): {"checkedAt": recent, "installed": "0.1.0", "error": "fetch_failed"}
            }
        }),
    );
    let r = scan::scan(&fx.paths);

    let linked = find(&r, Kind::Skill, "linked-skill");
    assert_eq!(linked.update, UpdateState::Available);
    assert_eq!(info(linked).latest.as_deref(), Some("bbbbbbb"));
    assert_eq!(linked.checked_at.as_deref(), Some(recent.as_str()));
    assert!(!info(linked).stale);

    let env = find(&r, Kind::Skill, "env-skill");
    assert_eq!(env.update, UpdateState::Latest);
    assert!(info(env).stale, "older than a day");
    let copied = find(&r, Kind::Skill, "copied-skill");
    assert_eq!(copied.update, UpdateState::Unchecked);
    assert_eq!(
        info(copied).problem.as_ref().unwrap().en(),
        "This skill’s folder was not found in the source"
    );
    // Not in the record: as before.
    let aliased = find(&r, Kind::Skill, "aliased-skill");
    assert_eq!(aliased.update, UpdateState::Unchecked);
    assert_eq!(aliased.checked_at, None);

    let demo = find(&r, Kind::Plugin, "demo");
    assert_eq!(demo.update, UpdateState::Available);
    assert_eq!(info(demo).latest.as_deref(), Some("1.1.0"));
    assert!(
        info(demo)
            .note
            .as_ref()
            .unwrap()
            .en()
            .contains("different version"),
        "{:?}",
        info(demo).note
    );
    // The skill in it shows what is known of the plugin, but is not
    // outdated by itself (the newer version is counted once).
    let ps = find(&r, Kind::Skill, "plugin-skill");
    assert_eq!(ps.update, UpdateState::Unchecked);
    assert_eq!(info(ps).latest.as_deref(), Some("1.1.0"));
    assert_eq!(ps.checked_at, demo.checked_at);
    assert!(!info(ps).can_apply);
    // Another installed version than when it was checked: not laid.
    let nodesc = find(&r, Kind::Plugin, "nodesc");
    assert_eq!(nodesc.update, UpdateState::Unchecked);
    assert_eq!(nodesc.checked_at, None);
    let cplug = find(&r, Kind::Plugin, "cplug");
    assert_eq!(cplug.update, UpdateState::Unchecked);
    assert_eq!(
        info(cplug).problem.as_ref().unwrap().en(),
        "Could not connect"
    );

    let s = r.updates.as_ref().unwrap();
    assert_eq!(s.checked_at.as_deref(), Some(recent.as_str()));
    assert!(!s.stale);
    assert!(s.rate_limited_until.is_some());
    let failed: Vec<&str> = s.failed.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(failed, ["copied-skill", "cplug"]);

    // The same list annotated again is the same.
    let mut again = r.clone();
    acm_core::update::annotate(&mut again, &fx.paths, &Store::load(&fx.paths));
    assert_eq!(
        serde_json::to_value(&again).unwrap(),
        serde_json::to_value(&r).unwrap()
    );

    // The time of the checks as a whole is the last full check's, not the
    // newest record's: one asset checked since does not make the whole list
    // look fresh (U-2).
    let mut store = Store::load(&fx.paths);
    store.last_full_check = Some(old.clone());
    store.save(&fx.paths).unwrap();
    let s = scan::scan(&fx.paths).updates.unwrap();
    assert_eq!(s.checked_at.as_deref(), Some(old.as_str()));
    assert!(s.stale, "the full check is older than a day");
    // Never checked as a whole: no time, whatever single checks ran.
    store.last_full_check = None;
    store.save(&fx.paths).unwrap();
    let s = scan::scan(&fx.paths).updates.unwrap();
    assert_eq!((s.checked_at, s.stale), (None, false));
}

/// An update made outside acm leaves no stale "outdated" behind.
#[test]
fn records_whose_facts_changed_are_not_laid() {
    let fx = fixture::build();
    let checked = "2026-02-02T00:00:00Z";
    store_file(
        &fx,
        &json!({"version": 1, "lock": {"owner/repo@main": {"checkedAt": checked, "folders": {"skills/linked-skill": NEW_SHA}}}}),
    );
    // The lock entry was written after the check (2026-02-03).
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "linked-skill");
    assert_eq!(a.update, UpdateState::Unchecked);
    assert_eq!(a.checked_at, None);
    // ... unless it is now what the source had then.
    let lock = fx.home.join(".agents/.skill-lock.json");
    let text = fs::read_to_string(&lock).unwrap();
    write(
        &lock,
        &text.replace("0123456789abcdef0123456789abcdef01234567", NEW_SHA),
    );
    let r = scan::scan(&fx.paths);
    assert_eq!(
        find(&r, Kind::Skill, "linked-skill").update,
        UpdateState::Latest
    );
}

#[test]
fn stored_checks_of_working_trees() {
    let fx = fixture::build();
    let top = linked_repo_skill(&fx, "gskill", "https://github.com/owner/tools.git");
    let paths = with_git(&fx);
    let key = state::git_key(&acm_core::safefs::real_path(&top).unwrap());
    let run = |rec: serde_json::Value| {
        let mut rec = rec;
        rec["checkedAt"] = json!(ago(60));
        store_file(&fx, &json!({"version": 1, "git": {key.clone(): rec}}));
        let r = scan::scan(&paths);
        find(&r, Kind::Skill, "gskill").clone()
    };
    let a = run(
        json!({"head": HEAD_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "behind", "behind": 3}),
    );
    assert_eq!(a.update, UpdateState::Available);
    assert_eq!(info(&a).latest.as_deref(), Some("bbbbbbb"));
    let a =
        run(json!({"head": HEAD_SHA, "branch": "main", "remoteSha": HEAD_SHA, "relation": "same"}));
    assert_eq!(a.update, UpdateState::Latest);
    assert_eq!(
        info(&a).note.as_ref().map(|n| n.en().to_string()),
        None,
        "nothing to add"
    );
    // Objects not fetched yet: behind, by a number not known yet (what the
    // check records, `git::check`).
    let a = run(
        json!({"head": HEAD_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "behind"}),
    );
    assert_eq!(a.update, UpdateState::Available);
    assert!(
        info(&a)
            .note
            .as_ref()
            .unwrap()
            .en()
            .contains("once they are fetched"),
        "{:?}",
        info(&a).note
    );
    // A relation the check could not tell says nothing.
    let a = run(
        json!({"head": HEAD_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "unknown"}),
    );
    assert_eq!(a.update, UpdateState::Unchecked);
    // Another HEAD than when it was checked (a pull outside acm).
    let a =
        run(json!({"head": NEW_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "behind"}));
    assert_eq!(a.update, UpdateState::Unchecked);
    assert_eq!(a.checked_at, None);
    let a = run(
        json!({"head": HEAD_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "behind", "error": "git_dirty"}),
    );
    assert_eq!(a.update, UpdateState::Available);
    assert!(!info(&a).can_apply);
    assert_eq!(
        info(&a).reason.as_ref().unwrap().en(),
        "acm does not update it because tracked files have uncommitted changes"
    );
    let a = run(
        json!({"head": HEAD_SHA, "branch": "main", "remoteSha": NEW_SHA, "relation": "diverged"}),
    );
    assert_eq!(a.update, UpdateState::Available);
    assert_eq!(
        info(&a).reason.as_ref().unwrap().en(),
        "acm cannot fast-forward it because the histories have diverged"
    );
    let a = run(json!({"head": HEAD_SHA, "branch": "main", "error": "git_auth"}));
    assert_eq!(a.update, UpdateState::Unchecked);
    assert_eq!(
        info(&a).problem.as_ref().unwrap().en(),
        "acm stopped because git asked for credentials"
    );
    assert!(a.checked_at.is_some());
}

#[test]
fn the_store_is_read_leniently_and_written_whole() {
    let fx = fixture::build();
    let file = fx.home.join(".acm/cache/updates.json");
    assert_eq!(Store::load(&fx.paths), Store::default());
    assert!(!fx.home.join(".acm").exists(), "loading makes nothing");
    for bad in [
        "{ broken".to_string(),
        r#"{"version": 2, "lock": {}}"#.to_string(),
        format!(r#"{{"version": 1, "pad": "{}"}}"#, "x".repeat(300 * 1024)),
    ] {
        write(&file, &bad);
        assert_eq!(Store::load(&fx.paths), Store::default());
        // The scan still works.
        let r = scan::scan(&fx.paths);
        assert_eq!(
            find(&r, Kind::Skill, "linked-skill").update,
            UpdateState::Unchecked
        );
    }
    fs::remove_dir_all(fx.home.join(".acm")).unwrap();

    let mut s = Store::default();
    s.lock.insert(
        "owner/repo@main".into(),
        state::LockRecord {
            checked_at: "2026-02-04T00:00:00Z".into(),
            folders: [("skills/linked-skill".to_string(), NEW_SHA.to_string())].into(),
            ..Default::default()
        },
    );
    s.save(&fx.paths).unwrap();
    assert_eq!(Store::load(&fx.paths), s);
    let names: Vec<String> = fs::read_dir(fx.home.join(".acm/cache"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["updates.json"], "no temporary file is left");
    // Saved again over it.
    s.github.rate_limited_until = Some("2026-02-04T01:00:00Z".into());
    s.save(&fx.paths).unwrap();
    assert_eq!(Store::load(&fx.paths), s);

    // Never through a link.
    fs::remove_dir_all(fx.home.join(".acm/cache")).unwrap();
    let elsewhere = fx.home.join("cache-elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    junction::create(&elsewhere, fx.home.join(".acm/cache")).unwrap();
    assert!(s.save(&fx.paths).is_err());
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
}

/// After an applied update, the list says "up to date" without a new
/// check: the lock file the plan wrote gives the folder's new sha.
#[test]
fn an_applied_update_is_recorded() {
    use acm_core::write::engine::{Applied, Change, Format, Plan, PlanKind, Role, Snap};
    use acm_core::write::subject::{LockUndo, Subject, UpdateSubject};

    let fx = fixture::build();
    let lock = fx.home.join(".agents/.skill-lock.json");
    let before = fs::read(&lock).unwrap();
    let text = String::from_utf8(before.clone()).unwrap();
    let after = text
        .replace("0123456789abcdef0123456789abcdef01234567", NEW_SHA)
        .replace("2026-02-03T04:05:06.000Z", "2026-03-01T00:00:00.000Z");
    let subject = UpdateSubject {
        asset_name: "linked-skill".into(),
        method: UpdateMethod::SkillLock,
        from: "0123456".into(),
        to: "bbbbbbb".into(),
        origin: "owner/repo".into(),
        lock: Some(LockUndo {
            file: lock.clone(),
            key: "linked-skill".into(),
            skill_folder_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            updated_at: Some("2026-02-03T04:05:06.000Z".into()),
            commit: None,
            commit_after: None,
            entry: None,
        }),
        git: None,
        created_dirs: Vec::new(),
        dir_roots: Vec::new(),
        assets: Vec::new(),
    };
    let plan = Plan::new(
        PlanKind::Update,
        subject.title(),
        None,
        None,
        vec![Change {
            path: lock.clone(),
            before: Snap::File(before),
            after: Snap::File(after.clone().into_bytes()),
            format: Format::Json,
            role: Role::Config,
            summary: None,
            warning: None,
        }],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject));
    let applied = Applied {
        backup_id: "x".into(),
        backup_dir: fx.home.join(".acm/backups/x"),
        notes: Vec::new(),
        outcome: None,
    };
    // As if the apply wrote it.
    write(&lock, &after);
    state::record_applied(&fx.paths, &plan, &applied);
    let s = Store::load(&fx.paths);
    assert_eq!(
        s.lock["owner/repo@main"].folders["skills/linked-skill"],
        NEW_SHA
    );
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Skill, "linked-skill");
    assert_eq!(a.update, UpdateState::Latest);
    assert_eq!(info(a).current.as_deref(), Some("bbbbbbb"));
}

/// After the official CLI updated a plugin, the record is tied to the
/// installed version as the list reads it (Claude Code's
/// `version@gitCommitSha`), so the list says "up to date" (C-2). A version
/// the CLI named that is not the installed one is not recorded.
#[test]
fn an_applied_plugin_update_is_laid_over_the_list() {
    use acm_core::update::{OutcomeKind, UpdateOutcome};
    use acm_core::write::engine::{Applied, Plan, PlanKind};
    use acm_core::write::subject::{Subject, UpdateSubject};

    let fx = fixture::build();
    let r = scan::scan(&fx.paths);
    let demo = find(&r, Kind::Plugin, "demo").clone();
    // As if `claude plugin update` wrote it.
    let file = fx.home.join(".claude/plugins/installed_plugins.json");
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("\"1.0.0\"", "\"1.1.0\"")
        .replace(
            "fedcba9876543210fedcba9876543210fedcba98",
            "0123456789abcdef0123456789abcdef01234567",
        );
    write(&file, &text);
    let subject = UpdateSubject {
        asset_name: "demo".into(),
        method: UpdateMethod::ClaudePlugin,
        from: "1.0.0".into(),
        to: "1.1.0".into(),
        origin: "demo@market".into(),
        lock: None,
        git: None,
        created_dirs: Vec::new(),
        dir_roots: Vec::new(),
        assets: Vec::new(),
    };
    let plan = Plan::new(
        PlanKind::Update,
        subject.title(),
        Some(demo.id.clone()),
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_subject(Subject::Update(subject));
    let applied = |to: &str| Applied {
        backup_id: "x".into(),
        backup_dir: fx.home.join(".acm/backups/x"),
        notes: Vec::new(),
        // The update's outcome, as the engine carries it (stage M widened
        // `Applied.outcome` to `Outcome`; an update's has the same fields).
        outcome: Some(
            UpdateOutcome {
                kind: OutcomeKind::Updated,
                from: Some("1.0.0".into()),
                to: Some(to.into()),
            }
            .into(),
        ),
    };
    // The CLI named another version than the one installed: no record.
    state::record_applied(&fx.paths, &plan, &applied("9.9.9"));
    assert!(!Store::load(&fx.paths).plugins.contains_key(&demo.id));
    state::record_applied(&fx.paths, &plan, &applied("1.1.0"));
    let s = Store::load(&fx.paths);
    assert_eq!(
        s.plugins[&demo.id].installed.as_deref(),
        Some("1.1.0@0123456789abcdef0123456789abcdef01234567")
    );
    let r = scan::scan(&fx.paths);
    let a = find(&r, Kind::Plugin, "demo");
    assert_eq!(a.update, UpdateState::Latest);
    assert_eq!(info(a).latest.as_deref(), Some("1.1.0"));
    assert!(a.checked_at.is_some());
}
