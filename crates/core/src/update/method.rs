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
//! The updates by git and by the official CLIs come in later stages of P5:
//! until then they are detected and checked, and the person gets the
//! command to run themselves.

use std::path::{Path, PathBuf};

use crate::model::{
    Asset, AssetsResponse, CliFound, CliState, GitFacts, HarnessId, Kind, LockFacts, PluginFacts,
    Scope, SourceKind, UpdateInfo, UpdateMethod, UpdateState,
};
use crate::paths::Paths;
use crate::safefs::real_path;
use crate::scan::gitdir;
use crate::scan::util::Display;
use crate::text::Text;
use crate::update::names;

/// acm applies the updates of git working trees (P5c). Until then, the
/// person is given the command.
const GIT_APPLY_READY: bool = false;
/// acm applies the plugin updates of the official CLIs (P5d).
const PLUGIN_APPLY_READY: bool = false;

/// The `skillPath` of the lock file without `/SKILL.md`: the folder in the
/// repository (`""` for a skill at its top).
pub fn lock_folder(skill_path: &str) -> Option<String> {
    let p = skill_path.trim();
    let cut = p.len().checked_sub("SKILL.md".len())?;
    let (head, tail) = (p.get(..cut)?, p.get(cut..)?);
    if !tail.eq_ignore_ascii_case("SKILL.md") {
        return None;
    }
    if head.is_empty() {
        return Some(String::new());
    }
    head.strip_suffix('/').map(str::to_string)
}

/// `owner/repo` of a lock entry: `source`, or its github.com URL.
pub fn lock_repo(lock: &LockFacts) -> Option<String> {
    let ok = |s: &str| {
        let mut it = s.split('/');
        let part = |p: Option<&str>| {
            p.is_some_and(|p| {
                !p.is_empty()
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            })
        };
        part(it.next()) && part(it.next()) && it.next().is_none()
    };
    if let Some(s) = lock.source.as_deref().filter(|s| ok(s)) {
        return Some(s.to_string());
    }
    let url = lock.source_url.as_deref()?;
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let rest = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let mut it = rest.split('/');
    let label = format!("{}/{}", it.next()?, it.next()?.trim_end_matches(".git"));
    ok(&label).then_some(label)
}

/// The ref of a lock entry (`None`: the default branch).
pub fn lock_ref(lock: &LockFacts) -> Option<&str> {
    lock.git_ref.as_deref().filter(|r| !r.is_empty())
}

/// A ref acm asks GitHub for: letters, digits and `._-` only (a ref with
/// `/` is not one acm has checked the URLs of).
pub fn lock_ref_ok(r: Option<&str>) -> bool {
    r.is_none_or(|r| {
        r.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    })
}

/// The lock entry's `sourceType` is `github`.
pub fn lock_from_github(lock: &LockFacts) -> bool {
    lock.source_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("github"))
}

/// The key of a lock entry's check in `updates.json`: `owner/repo@ref`
/// (`@HEAD` without a ref).
pub fn lock_record_key(repo: &str, git_ref: Option<&str>) -> String {
    format!("{repo}@{}", git_ref.unwrap_or("HEAD"))
}

fn is_hash40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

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
            let p = self.paths;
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
            self.roots = Some(out);
        }
        self.roots.as_deref().unwrap_or_default()
    }

    /// A path for PowerShell: `$HOME\…` for one in the home, with `` ` ``
    /// and `$` escaped (it goes between double quotes).
    fn ps_path(&self, p: &Path) -> String {
        let shown = self.display.path(p);
        let (head, rest) = match shown.strip_prefix('~') {
            Some(rest) => ("$HOME", rest.to_string()),
            None => ("", shown.clone()),
        };
        let rest = rest
            .replace('/', "\\")
            .replace('`', "``")
            .replace('$', "`$");
        format!("{head}{rest}")
    }
}

/// `true` when `p` or a folder between the home and it is a link.
fn link_on_the_way(home: &Path, p: &Path) -> bool {
    let mut cur = Some(p);
    while let Some(c) = cur {
        if !names::inside(home, c) {
            break;
        }
        if std::fs::symlink_metadata(c).is_ok_and(|m| m.file_type().is_symlink()) {
            return true;
        }
        cur = c.parent();
    }
    false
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
        (Kind::Plugin, Some(HarnessId::Codex)) => crate::text!(
            "Codex の公式の CLI には、プラグインを 1 件ずつ更新するコマンドがありません",
            "Codex’s official CLI has no command to update a single plugin"
        ),
        _ => crate::text!("acm では確かめられません", "acm cannot check it"),
    };
    Some(UpdateInfo {
        reason: Some(reason),
        ..UpdateInfo::default()
    })
}

// ---- the lock file's skills ----------------------------------------------------

/// Why acm does not check a lock entry (`None`: it can).
fn lock_check_refusal(lock: &LockFacts, two: bool) -> Option<Text> {
    if lock.version != Some(3) {
        return Some(crate::text!(
            "ロックファイルの版が 3 ではないため、acm では確かめません",
            "acm does not check it because the lock file is not version 3"
        ));
    }
    if !lock_from_github(lock) {
        return Some(crate::text!(
            "skills ツールが GitHub から入れたものではないため、acm では確かめません",
            "acm does not check it because the skills tool did not install it from GitHub"
        ));
    }
    if lock_repo(lock).is_none() {
        return Some(crate::text!(
            "ロックファイルに取得元のリポジトリ(owner/repo)が無いため、acm では確かめません",
            "acm does not check it because the lock file does not say which repository (owner/repo) it came from"
        ));
    }
    if !lock.skill_folder_hash.as_deref().is_some_and(is_hash40) {
        return Some(crate::text!(
            "ロックファイルのフォルダーのハッシュ(skillFolderHash)が 40 桁の 16 進数ではないため、acm では確かめません",
            "acm does not check it because the folder hash in the lock file (skillFolderHash) is not 40 hexadecimal digits"
        ));
    }
    let Some(path) = lock.skill_path.as_deref().filter(|p| !p.trim().is_empty()) else {
        return Some(crate::text!(
            "ロックファイルにリポジトリの中の場所(skillPath)が無いため、acm では確かめません",
            "acm does not check it because the lock file does not say where it is in its repository (skillPath)"
        ));
    };
    match lock_folder(path) {
        Some(f) if f.is_empty() => {
            return Some(crate::text!(
                "リポジトリの一番上にある skill は、acm ではまだ確かめません",
                "acm does not check a skill at the top of its repository yet"
            ));
        }
        Some(f) if names::check_relative(&f).is_ok() => {}
        _ => {
            return Some(crate::text!(
                "ロックファイルのリポジトリの中の場所(skillPath)の形式が想定と違うため、acm では確かめません",
                "acm does not check it because its place in the repository (skillPath) in the lock file is not in the expected form"
            ));
        }
    }
    if !lock_ref_ok(lock_ref(lock)) {
        return Some(crate::text!(
            "ロックファイルの ref に acm が扱わない文字が含まれるため、確かめません",
            "acm does not check it because the ref in the lock file holds characters acm does not handle"
        ));
    }
    if two {
        return Some(crate::text!(
            "更新元が 2 つ(ロックファイルと git の作業ツリー)あるため、acm では確かめません",
            "acm does not check it because it has two update sources (the lock file and a git working tree)"
        ));
    }
    None
}

/// Why acm does not update a lock entry it can check (`None`: it can).
fn lock_apply_refusal(lock: &LockFacts, env: &Env) -> Option<Text> {
    if lock.install_mode.as_deref() == Some("copy") {
        return Some(crate::text!(
            "写しで入れた skill(installMode が copy)のため、acm では更新できません",
            "acm cannot update it because it was installed as a copy (installMode is copy)"
        ));
    }
    if lock.skill_name.as_deref().is_some_and(|n| !n.is_empty()) {
        return Some(crate::text!(
            "別名で入れた skill のため、acm では更新できません",
            "acm cannot update it because it was installed under another name"
        ));
    }
    if is_link(&lock.file) {
        let p = env.display.path(&lock.file);
        return Some(crate::text!(
            "ロックファイル({p})がリンクのため、acm では更新できません",
            "acm cannot update it because the lock file ({p}) is a link",
            p = p,
        ));
    }
    if link_on_the_way(env.paths.home(), &lock.folder) {
        let p = env.display.path(&lock.folder);
        return Some(crate::text!(
            "skill のフォルダー({p})かその途中がリンクのため、acm では更新できません",
            "acm cannot update it because its folder ({p}) or a folder on the way to it is a link",
            p = p,
        ));
    }
    if std::fs::symlink_metadata(lock.folder.join(".git")).is_ok() {
        return Some(crate::text!(
            "skill のフォルダーに .git があるため、acm では更新できません",
            "acm cannot update it because its folder holds .git"
        ));
    }
    let found: Vec<PathBuf> = env
        .paths
        .skill_lock_locations()
        .into_iter()
        .filter(|f| f.is_file())
        .collect();
    if let [a, b, ..] = found.as_slice() {
        let (a, b) = (env.display.path(a), env.display.path(b));
        return Some(crate::text!(
            "ロックファイルが 2 か所({a} と {b})にあり、skills ツールがどちらを使うか分からないため、acm では更新できません",
            "acm cannot update it because there are two lock files ({a} and {b}) and acm cannot tell which one the skills tool uses",
            a = a,
            b = b,
        ));
    }
    None
}

fn lock_info(lock: &LockFacts, two: bool, env: &mut Env) -> UpdateInfo {
    let refusal = lock_check_refusal(lock, two);
    let can_check = refusal.is_none();
    let apply_refusal = if can_check {
        lock_apply_refusal(lock, env)
    } else {
        None
    };
    let can_apply = can_check && apply_refusal.is_none();
    let github = lock_from_github(lock);
    UpdateInfo {
        method: Some(UpdateMethod::SkillLock),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: lock.skill_folder_hash.as_deref().map(short),
        network: can_check.then(|| {
            crate::text!(
                "GitHub(api.github.com)に 1 回問い合わせます",
                "acm asks GitHub (api.github.com) once"
            )
        }),
        manual: (github && !can_apply).then(|| "npx skills update -g".to_string()),
        origin: lock_repo(lock),
        path_in_repo: lock
            .skill_path
            .as_deref()
            .and_then(lock_folder)
            .filter(|f| !f.is_empty()),
        git_ref: lock_ref(lock).map(str::to_string),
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
    if let Some(r) = held {
        let (p, q) = (env.display.path(&g.toplevel), env.display.path(&r));
        return Some(crate::text!(
            "作業ツリー({p})が、acm かハーネスの設定の置き場所({q})を含むため、acm では確かめません",
            "acm does not check it because its working tree ({p}) holds where acm or a harness keeps its settings ({q})",
            p = p,
            q = q,
        ));
    }
    None
}

/// Why acm does not check the working tree of `g` (`None`: it can).
fn git_check_refusal(g: &GitFacts, env: &mut Env) -> Option<Text> {
    if let Some(t) = git_boundary(g, env) {
        return Some(t);
    }
    if g.head.is_none() {
        return Some(if gitdir::is_reftable(&g.git_dir) {
            crate::text!(
                "リポジトリが reftable の形式で、HEAD をファイルから読めないため、acm では確かめません",
                "acm does not check it because the repository uses reftable, so acm cannot read HEAD from its files"
            )
        } else {
            crate::text!(
                "HEAD のコミットをファイルから読めないため、acm では確かめません",
                "acm does not check it because it cannot read the commit of HEAD from the files"
            )
        });
    }
    if g.branch.is_none() {
        return Some(crate::text!(
            "HEAD が枝の上にない(分離 HEAD の)ため、acm では確かめません",
            "acm does not check it because HEAD is not on a branch (detached HEAD)"
        ));
    }
    if env.cli.git == CliState::Missing {
        return Some(crate::text!(
            "git が見つからないため、acm では確かめられません",
            "acm cannot check it because git was not found"
        ));
    }
    None
}

fn git_info(a: &Asset, g: &GitFacts, env: &mut Env) -> UpdateInfo {
    let refusal = git_check_refusal(g, env);
    let can_check = refusal.is_none();
    let label = a.source.label.as_str();
    let network = can_check.then(|| match gitdir::host_of_label(label) {
        Some(host) => crate::text!(
            "git が {host} に問い合わせます(acm の許可リストの外です)",
            "git asks {host} (outside acm’s allow list)",
            host = host,
        ),
        None => crate::text!(
            "git がこのパソコンのリポジトリを読みます(通信しません)",
            "git reads a repository on this computer (no network)"
        ),
    });
    let apply_refusal = if !can_check {
        None
    } else if !GIT_APPLY_READY {
        Some(super::not_yet())
    } else {
        None
    };
    let can_apply = can_check && apply_refusal.is_none();
    let top = env.ps_path(&g.toplevel);
    UpdateInfo {
        method: Some(UpdateMethod::Git),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: g.head.as_deref().map(short),
        network,
        manual: (!can_apply).then(|| format!("git -C \"{top}\" pull --ff-only")),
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
    let refusal = if p.scope != Scope::User {
        Some(crate::text!(
            "ユーザーの範囲ではない(プロジェクトかローカルの)プラグインのため、acm では確かめません",
            "acm does not check it because it is not installed for the user (it is a project or local plugin)"
        ))
    } else if p.marketplace.is_none() {
        Some(crate::text!(
            "marketplace から入れたものではないため、acm では確かめません",
            "acm does not check it because it was not installed from a marketplace"
        ))
    } else {
        None
    };
    let can_check = refusal.is_none();
    let (program, state) = match p.harness {
        HarnessId::Claude => ("claude", env.cli.claude),
        _ => ("copilot", env.cli.copilot),
    };
    let apply_refusal = if !can_check {
        None
    } else if !PLUGIN_APPLY_READY {
        Some(super::not_yet())
    } else if !crate::write::toggle::valid_plugin_key(&p.key) {
        Some(crate::text!(
            "プラグインの名前に acm が扱わない文字が含まれるため、更新できません",
            "acm cannot update it because the plugin’s name holds characters acm does not handle"
        ))
    } else {
        match state {
            CliState::Ready => None,
            CliState::Missing => Some(crate::text!(
                "{cli} が見つからないため、acm では更新できません",
                "acm cannot update it because {cli} was not found",
                cli = program,
            )),
            CliState::Moved(var) => Some(crate::text!(
                "{var} が設定されているため、acm では更新できません",
                "acm cannot update it because {var} is set",
                var = var,
            )),
        }
    };
    let can_apply = can_check && apply_refusal.is_none();
    let manual = (can_check && !can_apply && crate::write::toggle::valid_plugin_key(&p.key)).then(
        || match p.harness {
            HarnessId::Claude => format!("claude plugin update {} --scope user", p.key),
            _ => format!("copilot plugin update {}", p.key),
        },
    );
    UpdateInfo {
        method: Some(method),
        can_check,
        can_apply,
        reason: refusal.or(apply_refusal),
        current: p.version.clone(),
        network: can_check.then(|| {
            crate::text!(
                "手元の marketplace の写しと比べます(通信しません)",
                "acm compares it with the local copy of the marketplace (no network)"
            )
        }),
        manual,
        origin: Some(p.key.clone()),
        ..UpdateInfo::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_folders() {
        assert_eq!(
            lock_folder("skills/x/SKILL.md").as_deref(),
            Some("skills/x")
        );
        assert_eq!(
            lock_folder("skills/x/skill.md").as_deref(),
            Some("skills/x")
        );
        assert_eq!(lock_folder("SKILL.md").as_deref(), Some(""));
        assert_eq!(lock_folder("skills/x"), None);
        assert_eq!(lock_folder("skills/xSKILL.md"), None);
    }

    #[test]
    fn lock_repos_and_refs() {
        let mut l = LockFacts {
            source: Some("owner/repo".into()),
            ..LockFacts::default()
        };
        assert_eq!(lock_repo(&l).as_deref(), Some("owner/repo"));
        l.source = Some("https://example.com/x".into());
        l.source_url = Some("https://github.com/o/r.git".into());
        assert_eq!(lock_repo(&l).as_deref(), Some("o/r"));
        l.source_url = Some("https://gitlab.com/o/r".into());
        assert_eq!(lock_repo(&l), None);
        assert_eq!(lock_ref(&l), None);
        assert!(lock_ref_ok(lock_ref(&l)));
        l.git_ref = Some(String::new());
        assert_eq!(lock_ref(&l), None);
        l.git_ref = Some("v1.2_x-y".into());
        assert_eq!(lock_ref(&l), Some("v1.2_x-y"));
        assert!(lock_ref_ok(lock_ref(&l)));
        l.git_ref = Some("feature/x".into());
        assert!(!lock_ref_ok(lock_ref(&l)));
        assert_eq!(lock_record_key("o/r", None), "o/r@HEAD");
        assert_eq!(lock_record_key("o/r", Some("main")), "o/r@main");
    }

    #[test]
    fn powershell_paths() {
        let paths = Paths::from_home(r"C:\Users\someone");
        let env = Env {
            paths: &paths,
            cli: CliFound::default(),
            display: Display::new(paths.home()),
            roots: None,
        };
        assert_eq!(
            env.ps_path(Path::new(r"C:\Users\someone\dev\a$b")),
            r"$HOME\dev\a`$b"
        );
        assert_eq!(env.ps_path(Path::new(r"D:\r")), r"D:\r");
    }
}
