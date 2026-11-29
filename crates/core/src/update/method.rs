//! Which way an asset is checked and updated (P5), decided from what the
//! scan found ([`crate::model::UpdateFacts`]) without the network and
//! without starting a program: the lock file of the skills tool, a git
//! working tree behind a link, an installed plugin, or the plugin an item
//! comes with. It fills [`crate::model::Asset::update_info`]: the method,
//! whether acm can check and update it (and why not), the installed
//! version, what a check asks over the network and the command the person
//! can run themselves.
//!
//! The state it leaves is the scan's first one: `unknown` without an
//! update source, `unchecked` otherwise (also when acm cannot check it:
//! `canCheck` is false and the reason says why). [`super::state::overlay`]
//! lays the stored checks over it. Everything is made again from the facts
//! each time, so the list can be annotated again.
//!
//! acm updates the lock-file skills, the git working trees (P5c: a
//! fast-forward) and the plugins of Claude Code and Copilot (P5d: their
//! official CLIs, when the CLI is found and writes where acm reads, the
//! plugin is in the user's scope, from a marketplace that is not a
//! directory one of Copilot, with a name acm passes on and a version). For
//! any asset acm cannot update, the person gets the command to run
//! themselves when there is one.

use std::path::{Path, PathBuf};

use crate::market::text::{github_repo_of, is_owner_repo};
use crate::model::{
    Asset, AssetsResponse, CliFound, CliState, GitFacts, HarnessId, Kind, LockFacts, PluginFacts,
    SourceKind, UpdateInfo, UpdateMethod, UpdateState,
};
use crate::paths::Paths;
use crate::safefs::real_path;
use crate::scan::gitdir;
use crate::scan::util::Display;
use crate::text::Text;
use crate::text::update::{manual, network, reason};
use crate::update::{lock, names};

/// acm applies the updates of git working trees (P5c: a fast-forward,
/// `update::git::plan`).
const GIT_APPLY_READY: bool = true;
/// acm applies the plugin updates of the official CLIs (P5d,
/// `update::plugins::plan`).
const PLUGIN_APPLY_READY: bool = true;

/// The first 7 characters, as versions of hashes are shown.
pub fn short(s: &str) -> String {
    s.chars().take(7).collect()
}

/// What the method decisions read besides an asset's facts.
struct Env<'a> {
    paths: &'a Paths,
    cli: CliFound,
    display: Display,
    /// The places of acm's and the harnesses' settings (and the lock
    /// files), as written and resolved: a working tree holding one is not
    /// checked.
    roots: Option<Vec<PathBuf>>,
}

impl Env<'_> {
    fn roots(&mut self) -> &[PathBuf] {
        if self.roots.is_none() {
            self.roots = Some(held_roots(self.paths));
        }
        self.roots.as_deref().unwrap_or_default()
    }
}

/// The places of acm's and the harnesses' settings and the lock files, as
/// written and resolved (links, junctions and 8.3 names followed): git
/// never works in a tree that holds one.
fn held_roots(p: &Paths) -> Vec<PathBuf> {
    let mut out = vec![
        p.state_dir(),
        p.claude_dir(),
        p.home().join(".agents"),
        p.shared_skills(),
        p.copilot_dir(),
        p.codex_dir(),
        p.opencode_dir(),
        p.strata_home().to_path_buf(),
        p.dsh_home().to_path_buf(),
    ];
    out.extend(p.skill_lock_locations());
    let resolved: Vec<PathBuf> = out.iter().filter_map(|r| real_path(r)).collect();
    out.extend(resolved);
    out
}

/// The place of acm's or a harness's settings that the working tree `top`
/// holds (`~` form), the rule [`annotate`] applies to a new update, read
/// again for an undo, its restore and right before a git command (the
/// person may have moved a folder since). `None`: it holds none.
pub(crate) fn toplevel_holds(paths: &Paths, top: &Path) -> Option<String> {
    held_roots(paths)
        .iter()
        .find(|r| names::contains(top, r))
        .map(|r| Display::new(paths.home()).path(r))
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Fills the update info of every asset of a scan (see the module docs).
pub fn annotate(resp: &mut AssetsResponse, paths: &Paths) {
    let mut env = Env {
        paths,
        cli: resp.cli,
        display: Display::new(paths.home()),
        roots: None,
    };
    for a in &mut resp.assets {
        let info = decide(a, &mut env);
        // A lock entry that is not from GitHub has no source to show (its
        // info still says why acm does not check it).
        a.update = if info.is_none() || a.source.kind == SourceKind::Manual {
            UpdateState::Unknown
        } else {
            UpdateState::Unchecked
        };
        a.update_info = info;
        a.checked_at = None;
    }
}

fn decide(a: &Asset, env: &mut Env) -> Option<UpdateInfo> {
    if let Some(parent) = &a.upd.parent_plugin {
        // Mirrored from the plugin by `state::overlay`.
        return Some(UpdateInfo {
            method: Some(UpdateMethod::ViaPlugin),
            parent: Some(parent.clone()),
            ..UpdateInfo::default()
        });
    }
    if a.stashed {
        return None;
    }
    let git = a.upd.git.as_ref();
    if let Some(lock) = &a.upd.lock {
        let two = git.is_some_and(|g| git_boundary(g, env).is_none());
        return Some(lock_info(lock, two, env));
    }
    if let Some(g) = git {
        return Some(git_info(a, g, env));
    }
    if a.source.kind == SourceKind::Manual {
        return None;
    }
    if let Some(p) = &a.upd.plugin {
        return Some(plugin_info(p, env));
    }
    let reason = match (a.kind, a.readers.first().map(|r| r.harness)) {
        (Kind::Plugin, Some(HarnessId::Codex)) => reason::codex_plugin(),
        (Kind::Plugin, Some(HarnessId::Opencode)) => reason::opencode_plugin(),
        _ => crate::text!("acm では確かめられません", "acm cannot check it"),
    };
    Some(UpdateInfo {
        reason: Some(reason),
        ..UpdateInfo::default()
    })
}

// ---- the lock file's skills ----------------------------------------------------

/// A lock-file skill: checked when [`lock::source_of`] knows its source
/// (the check and the plan use the same function), updated unless
/// [`lock::apply_refusal`] says why not.
fn lock_info(lock: &LockFacts, two: bool, env: &mut Env) -> UpdateInfo {
    let src = lock::source_of(lock);
    let refusal = match &src {
        Err(why) => Some(why.clone()),
        Ok(_) if two => Some(reason::git_also_in_lock()),
        Ok(_) => None,
    };
    let can_check = refusal.is_none();
    let apply_refusal = if can_check {
        lock::apply_refusal(env.paths, lock)
    } else {
        None
    };
    let can_apply = can_check && apply_refusal.is_none();
    let src = src.ok();
    // The skills tool can update what it installed from GitHub, also when
    // acm cannot read where it comes from (a skill at the top of its
    // repository, ...).
    let github = lock
        .source_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("github"));
    // The skills tool reads a lock file older than its version 3 as empty:
    // its `update` would change nothing.
    let tool_reads_it = lock.version.is_none_or(|v| v >= 3);
    let repo = src.as_ref().map(lock::LockSource::repo_slug).or_else(|| {
        github
            .then(|| {
                lock.source
                    .clone()
                    .filter(|s| is_owner_repo(s))
                    .or_else(|| lock.source_url.as_deref().and_then(github_repo_of))
            })
            .flatten()
    });
    UpdateInfo {
        method: Some(UpdateMethod::SkillLock),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: lock.skill_folder_hash.as_deref().map(short),
        network: can_check.then(|| network::github(1)),
        manual: (github && tool_reads_it && !can_apply).then(|| manual::skill_lock(&lock.key)),
        origin: repo,
        path_in_repo: src.as_ref().map(|s| s.folder.clone()),
        git_ref: src.as_ref().and_then(|s| s.git_ref.clone()),
        ..UpdateInfo::default()
    }
}

// ---- git working trees ------------------------------------------------------------

/// Why the working tree of `g` is not one acm checks, whatever its state:
/// its `.git` is not a folder, or it holds the settings of acm or of a
/// harness. `None`: it is a candidate.
fn git_boundary(g: &GitFacts, env: &mut Env) -> Option<Text> {
    if !g.git_dir.is_dir() || is_link(&g.git_dir) {
        return Some(crate::text!(
            ".git がフォルダーではない(サブモジュールか worktree の)ため、acm では確かめません",
            "acm does not check it because its .git is not a folder (a submodule or a worktree)"
        ));
    }
    let held = env
        .roots()
        .iter()
        .find(|r| names::contains(&g.toplevel, r))
        .cloned();
    held.map(|r| reason::git_toplevel_holds(&env.display.path(&r)))
}

/// Why acm does not check the working tree of `g` (`None`: it can), and
/// whether `git pull --ff-only` of the person's own could still work there
/// (the command is offered only then: not on a detached `HEAD`, without
/// git, or in a tree that holds the settings of acm or of a harness).
fn git_check_refusal(g: &GitFacts, env: &mut Env) -> Option<(Text, bool)> {
    if let Some(t) = git_boundary(g, env) {
        // A `.git` file (a submodule or a worktree) pulls as any tree.
        let pull = !g.git_dir.is_dir() || is_link(&g.git_dir);
        return Some((t, pull));
    }
    if gitdir::is_partial_clone(&g.git_dir) {
        return Some((reason::git_partial(), true));
    }
    if g.head.is_none() {
        return Some((
            if gitdir::is_reftable(&g.git_dir) {
                reason::git_reftable()
            } else {
                reason::git_head_unreadable()
            },
            true,
        ));
    }
    if g.branch.is_none() {
        return Some((
            crate::text!(
                "HEAD が枝の上にない(分離 HEAD の)ため、acm では確かめません",
                "acm does not check it because HEAD is not on a branch (detached HEAD)"
            ),
            false,
        ));
    }
    if env.cli.git == CliState::Missing {
        return Some((
            crate::text!(
                "git が見つからないため、acm では確かめられません",
                "acm cannot check it because git was not found"
            ),
            false,
        ));
    }
    None
}

fn git_info(a: &Asset, g: &GitFacts, env: &mut Env) -> UpdateInfo {
    let (refusal, mut pull) = match git_check_refusal(g, env) {
        Some((t, pull)) => (Some(t), pull),
        None => (None, false),
    };
    let can_check = refusal.is_none();
    let label = a.source.label.as_str();
    let network = can_check.then(|| match gitdir::host_of_label(label) {
        Some(host) => network::git(Some(host)),
        // A folder on a drive mapped to a share is on another computer.
        None => match gitdir::network_drive_of_label(label) {
            Some(drive) => network::git(Some(&drive)),
            None => network::git_local(),
        },
    });
    // What the check records (uncommitted changes, a lock, histories that
    // diverged) is laid over this by `state::overlay`; the plan reads the
    // tree again anyway.
    let apply_refusal = if !can_check {
        None
    } else if !GIT_APPLY_READY {
        pull = true;
        Some(super::not_yet())
    } else if g.toplevel.to_str().is_none() {
        pull = true;
        Some(reason::git_path_not_unicode())
    } else {
        None
    };
    let can_apply = can_check && apply_refusal.is_none();
    UpdateInfo {
        method: Some(UpdateMethod::Git),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: g.head.as_deref().map(short),
        network,
        manual: (!can_apply && pull).then(|| manual::git(env.paths.home(), &g.toplevel)),
        origin: label.strip_prefix("git: ").map(str::to_string),
        git_ref: g.branch.clone(),
        ..UpdateInfo::default()
    }
}

// ---- plugins ------------------------------------------------------------------------

fn plugin_info(p: &PluginFacts, env: &Env) -> UpdateInfo {
    let method = match p.harness {
        HarnessId::Claude => UpdateMethod::ClaudePlugin,
        _ => UpdateMethod::CopilotPlugin,
    };
    let refusal = if let Some(why) = reason::plugin_scope(p.scope) {
        Some(why)
    } else if p.marketplace.is_none() {
        Some(reason::copilot_direct())
    } else if p.from_directory {
        // No command either: running Copilot's CLI clears it.
        Some(reason::copilot_directory())
    } else {
        None
    };
    let can_check = refusal.is_none();
    let (program, state) = match p.harness {
        HarnessId::Claude => ("claude", env.cli.claude),
        _ => ("copilot", env.cli.copilot),
    };
    let valid_key = crate::write::toggle::valid_plugin_key(&p.key);
    let apply_refusal = if !can_check {
        None
    } else if !PLUGIN_APPLY_READY {
        Some(super::not_yet())
    } else if !valid_key {
        Some(reason::plugin_bad_key())
    } else {
        match state {
            CliState::Ready if p.version.is_none() => Some(reason::plugin_no_version()),
            CliState::Ready => None,
            CliState::Missing => Some(reason::plugin_cli_missing(p.harness.name(), program)),
            CliState::Moved(var) => Some(reason::plugin_cli_moved(var, program)),
        }
    };
    let can_apply = can_check && apply_refusal.is_none();
    let manual = (can_check && !can_apply && valid_key).then(|| match p.harness {
        HarnessId::Claude => manual::claude_plugin(&p.key),
        _ => manual::copilot_plugin(&p.key),
    });
    UpdateInfo {
        method: Some(method),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: p.version.clone(),
        network: can_check.then(network::local_copy),
        manual,
        origin: Some(p.key.clone()),
        ..UpdateInfo::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(paths: &Paths) -> Env<'_> {
        Env {
            paths,
            cli: CliFound::default(),
            display: Display::new(paths.home()),
            roots: None,
        }
    }

    /// A plugin is updated by its CLI when the CLI is found and writes where
    /// acm reads, and the installed record has a version; otherwise the
    /// reason, and the command to run when there is one.
    #[test]
    fn plugins_are_updated_by_their_cli() {
        let paths = Paths::from_home(r"C:\Users\someone");
        let mut env = env(&paths);
        let mut p = PluginFacts {
            harness: HarnessId::Claude,
            key: "demo@market".into(),
            scope: crate::model::Scope::User,
            version: Some("1.0.0".into()),
            git_commit_sha: None,
            install_path: None,
            marketplace: Some("market".into()),
            from_directory: false,
        };
        let i = plugin_info(&p, &env);
        assert!(i.can_check && !i.can_apply, "no CLI: {i:?}");
        assert_eq!(
            i.manual.as_deref(),
            Some("claude plugin update demo@market --scope user")
        );
        env.cli.claude = CliState::Ready;
        let i = plugin_info(&p, &env);
        assert!(i.can_apply, "{i:?}");
        assert_eq!((i.reason, i.manual), (None, None));
        p.version = None;
        let i = plugin_info(&p, &env);
        assert!(!i.can_apply);
        assert_eq!(i.reason, Some(reason::plugin_no_version()));
        p.version = Some("1.0.0".into());
        env.cli.claude = CliState::Moved("CLAUDE_CONFIG_DIR");
        let i = plugin_info(&p, &env);
        assert!(!i.can_apply);
        assert!(i.reason.unwrap().en().contains("CLAUDE_CONFIG_DIR"));
        // Copilot: a directory marketplace's plugin is not even checked.
        p.harness = HarnessId::Copilot;
        p.from_directory = true;
        env.cli.copilot = CliState::Ready;
        let i = plugin_info(&p, &env);
        assert!(!i.can_check && !i.can_apply && i.manual.is_none());
    }

    /// A lock entry is read as the check and the plan read it
    /// ([`lock::source_of`]): the same repository, folder and ref.
    #[test]
    fn lock_entries_read_as_their_source() {
        let paths = Paths::from_home(r"C:\Users\someone");
        let mut env = env(&paths);
        let mut l = LockFacts {
            file: paths.skill_lock(),
            key: "pdf".into(),
            version: Some(3),
            source: Some("o/r".into()),
            source_type: Some("github".into()),
            skill_path: Some("skills/pdf/SKILL.md".into()),
            skill_folder_hash: Some("a".repeat(40)),
            git_ref: Some("main".into()),
            folder: paths.shared_skills().join("pdf"),
            ..LockFacts::default()
        };
        let i = lock_info(&l, false, &mut env);
        assert!(i.can_check && i.can_apply, "{i:?}");
        assert_eq!(i.origin.as_deref(), Some("o/r"));
        assert_eq!(i.path_in_repo.as_deref(), Some("skills/pdf"));
        assert_eq!(i.git_ref.as_deref(), Some("main"));
        assert_eq!(i.current.as_deref(), Some("aaaaaaa"));
        assert_eq!(i.manual, None);
        // Two update sources: neither is checked.
        let i = lock_info(&l, true, &mut env);
        assert!(!i.can_check && !i.can_apply);
        assert_eq!(i.reason, Some(reason::git_also_in_lock()));
        // Not from GitHub: no source, so no command either.
        l.source_type = None;
        let i = lock_info(&l, false, &mut env);
        assert!(!i.can_check);
        assert_eq!(i.reason, Some(reason::lock_not_github()));
        assert_eq!((i.origin, i.manual), (None, None), "not from GitHub");
        // Installed under another name: checked, and the command updates it.
        l.source_type = Some("github".into());
        l.skill_name = Some("other".into());
        let i = lock_info(&l, false, &mut env);
        assert!(i.can_check && !i.can_apply);
        assert_eq!(i.manual.as_deref(), Some("npx skills update pdf -g"));
        // A lock file before version 3: the skills tool reads it as empty,
        // so its command would update nothing (C-6). A later version it
        // reads as it is.
        l.skill_name = None;
        l.version = Some(2);
        let i = lock_info(&l, false, &mut env);
        assert!(!i.can_check);
        assert_eq!(i.reason, Some(reason::lock_version()));
        assert_eq!(i.manual, None);
        l.version = Some(4);
        let i = lock_info(&l, false, &mut env);
        assert_eq!(i.manual.as_deref(), Some("npx skills update pdf -g"));
    }
}
