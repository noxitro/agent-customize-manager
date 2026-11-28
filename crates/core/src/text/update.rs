//! The sentences of the updates (P5), written once for every area that
//! shows them:
//!
//! - [`reason`]: why acm does not check an asset, or cannot update it
//!   (`UpdateInfo.reason`, decided by the scan);
//! - [`network`]: what a check asks over the network, said before it runs
//!   (`UpdateInfo.network`), and [`note`]: what a plugin's check compared;
//! - [`check_problem`]: why the last check failed, made again from the code
//!   `updates.json` stores (`UpdateInfo.problem`, `FailedCheck.problem`);
//! - [`refuse`]: why acm makes no plan for a lock-file skill (the lines of
//!   `UpdateError::Refused`);
//! - [`caution`] and [`fetch`]: what the confirmation screen says about a
//!   plan (`UpdatePlanInfo.cautions`, `NetworkUse.what`);
//! - [`manual`]: the command the person can run themselves
//!   (`UpdateInfo.manual`), not translated.
//!
//! Dates and times are never part of a sentence (no `{date}`, no
//! `{time}`): they travel as ISO 8601 fields (`checkedAt`,
//! `rateLimitedUntil`, `copyDate`, ...) and the screen writes them in its
//! own language and time zone. Names and paths that come from a source
//! (GitHub's file list, a commit) are cut to one short line first.

use crate::market::text::line;
use crate::model::{Scope, UpdateCode, UpdateMethod};
use crate::text;
use crate::text::{Sep, Text};

/// Characters of a name or path from a source kept in a sentence.
const MAX_NAME: usize = 160;

/// A name or path from a source, on one short line.
fn name(s: &str) -> String {
    line(s, MAX_NAME)
}

/// Why acm does not check an asset, or cannot update it. One clause each,
/// without an end (the screen shows it next to the asset). Paths are given
/// in the `~` form.
pub mod reason {
    use super::*;

    // ---- lock-file skills: not checked ----------------------------------------------

    /// The lock file's `version` is not 3.
    pub fn lock_version() -> Text {
        text!(
            "ロックファイルの版が 3 ではないため、acm では確かめません",
            "acm does not check it because the lock file is not version 3"
        )
    }

    /// `sourceType` is not `github` (or missing).
    pub fn lock_not_github() -> Text {
        text!(
            "skills ツールが GitHub から入れたものではないため、acm では確かめません",
            "acm does not check it because the skills tool did not install it from GitHub"
        )
    }

    /// `skillFolderHash` is missing or not 40 hex digits.
    pub fn lock_no_hash() -> Text {
        text!(
            "ロックファイルの skillFolderHash が無いか、形が正しくないため、acm では確かめません",
            "acm does not check it because the lock file has no valid skillFolderHash for it"
        )
    }

    /// `skillPath` is missing.
    pub fn lock_no_skill_path() -> Text {
        text!(
            "ロックファイルに skillPath が無いため、acm では確かめません",
            "acm does not check it because the lock file has no skillPath for it"
        )
    }

    /// `skillPath` is the `SKILL.md` at the top of the repository.
    pub fn lock_root_skill() -> Text {
        text!(
            "リポジトリの一番上に置かれた skill は、acm ではまだ確かめません",
            "acm does not check a skill at the top of its repository yet"
        )
    }

    /// `ref` holds characters other than `[A-Za-z0-9._-]`.
    pub fn lock_bad_ref() -> Text {
        text!(
            "ref に acm が扱わない文字があるため、acm では確かめません",
            "acm does not check it because its ref holds characters acm does not handle"
        )
    }

    /// Two keys of the lock file differ only in case.
    pub fn lock_case_clash() -> Text {
        text!(
            "ロックファイルに、大文字と小文字だけが違う名前が並んでいるため、acm では確かめません",
            "acm does not check it because the lock file lists names that differ only in case"
        )
    }

    // ---- lock-file skills: checked, not updated -------------------------------------

    /// There is a lock file in both places (`$XDG_STATE_HOME` and
    /// `~/.agents`); `a` and `b` in the `~` form.
    pub fn lock_two_files(a: &str, b: &str) -> Text {
        text!(
            "ロックファイルが 2 か所({a} と {b})にあり、skills ツールがどちらを使うか分からないため、acm では更新できません",
            "acm cannot update it because there are lock files in two places ({a} and {b}) and acm cannot tell which one the skills tool uses",
            a = a,
            b = b,
        )
    }

    /// `installMode` is `copy`.
    pub fn lock_copy() -> Text {
        text!(
            "skills ツールが写しとして入れたもの(installMode が copy)のため、acm では更新できません",
            "acm cannot update it because the skills tool installed it as a copy (installMode is copy)"
        )
    }

    /// `skillName` is set (installed under another name).
    pub fn lock_renamed() -> Text {
        text!(
            "別名で入れた skill のため、acm では更新できません",
            "acm cannot update it because it was installed under another name"
        )
    }

    /// The lock file is a link.
    pub fn lock_file_link() -> Text {
        text!(
            "ロックファイルがリンクのため、acm では更新できません",
            "acm cannot update it because the lock file is a link"
        )
    }

    /// The canonical skill folder (`~` form), or a folder on its way, is a
    /// link.
    pub fn lock_folder_link(p: &str) -> Text {
        text!(
            "skill のフォルダー({p})がリンクのため、acm では更新できません",
            "acm cannot update it because its skill folder ({p}) is a link",
            p = p,
        )
    }

    /// The canonical skill folder (`~` form) is not there as a folder.
    pub fn lock_folder_missing(p: &str) -> Text {
        text!(
            "skill のフォルダー({p})が見つからないため、acm では更新できません",
            "acm cannot update it because its skill folder ({p}) was not found",
            p = p,
        )
    }

    /// The canonical skill folder holds a `.git`.
    pub fn lock_folder_git() -> Text {
        text!(
            "skill のフォルダーに .git があるため(git で管理されているため)、acm では更新できません",
            "acm cannot update it because its skill folder holds a .git (git manages it)"
        )
    }

    // ---- git working trees -------------------------------------------------------

    /// `.git` is a file (a submodule or a worktree).
    pub fn git_dot_git_file() -> Text {
        text!(
            ".git がファイル(submodule か worktree)のため、acm では確かめません",
            "acm does not check it because its .git is a file (a submodule or a worktree)"
        )
    }

    /// The real folder is on a network location.
    pub fn git_network_location() -> Text {
        text!(
            "ネットワーク上の場所にあるため、acm では確かめません",
            "acm does not check it because it is on a network location"
        )
    }

    /// The working tree is the home folder or a folder above it.
    pub fn git_toplevel_home() -> Text {
        text!(
            "作業ツリーがホームのフォルダーか、その上にあるため、acm では確かめません",
            "acm does not check it because its working tree is the home folder or a folder above it"
        )
    }

    /// The working tree holds a folder of acm or of a harness, or the lock
    /// file (`p`, `~` form).
    pub fn git_toplevel_holds(p: &str) -> Text {
        text!(
            "作業ツリーの中に acm かハーネスの置き場所({p})があるため、acm では確かめません",
            "acm does not check it because its working tree holds a folder that acm or a harness uses ({p})",
            p = p,
        )
    }

    /// The lock file lists it too.
    pub fn git_also_in_lock() -> Text {
        text!(
            "ロックファイルにも載っていて、更新元が 2 つあるため、acm では確かめません",
            "acm does not check it because the lock file lists it too, so it has two update sources"
        )
    }

    /// `HEAD` cannot be read from the files of `.git`.
    pub fn git_head_unreadable() -> Text {
        text!(
            "HEAD を読めないため、acm では確かめません",
            "acm does not check it because it cannot read HEAD"
        )
    }

    /// The repository keeps its refs as a reftable.
    pub fn git_reftable() -> Text {
        text!(
            "ref を reftable の形式で持つリポジトリのため、acm では確かめません(HEAD を読めません)",
            "acm does not check it because the repository keeps its refs as a reftable, which acm does not read"
        )
    }

    // ---- plugins -----------------------------------------------------------------

    /// A Codex plugin.
    pub fn codex_plugin() -> Text {
        text!(
            "Codex の公式の CLI には、プラグインを 1 件ずつ更新するコマンドがありません",
            "Codex’s official CLI has no command to update a single plugin"
        )
    }

    /// An OpenCode plugin.
    pub fn opencode_plugin() -> Text {
        text!(
            "OpenCode のプラグインには、acm が更新を確かめる手段がありません",
            "acm has no way to check OpenCode plugins for updates"
        )
    }

    /// A Copilot plugin installed without a marketplace (`_direct`).
    pub fn copilot_direct() -> Text {
        text!(
            "marketplace を通さずに入れたプラグインのため、acm では確かめられません",
            "acm cannot check it because it was installed without a marketplace"
        )
    }

    /// A Copilot plugin from a marketplace in a local folder.
    pub fn copilot_directory_marketplace() -> Text {
        text!(
            "手元のフォルダーにある marketplace から入れたプラグインのため、acm では確かめられません",
            "acm cannot check it because it came from a marketplace in a local folder"
        )
    }

    /// A plugin installed for a project (`None` for the user's scope,
    /// which acm updates).
    pub fn plugin_scope(scope: Scope) -> Option<Text> {
        match scope {
            Scope::User => None,
            Scope::Project => Some(text!(
                "project の範囲に入れたプラグインのため、acm では更新できません",
                "acm cannot update it because it is installed in the project scope"
            )),
            Scope::Local => Some(text!(
                "local の範囲に入れたプラグインのため、acm では更新できません",
                "acm cannot update it because it is installed in the local scope"
            )),
        }
    }

    /// The local copy of the marketplace does not tell its version (its
    /// source is not a folder of the copy, or no version is written).
    pub fn plugin_no_way() -> Text {
        text!(
            "確かめる手段がありません(CLI に任せます)",
            "acm has no way to check it (the CLI checks when it updates)"
        )
    }

    /// The CLI (`label`: the harness, `program`: its command) was not found.
    pub fn plugin_cli_missing(label: &str, program: &str) -> Text {
        text!(
            "{label} の CLI({program})が見つからないため、acm では更新できません",
            "acm cannot update it because the {label} CLI ({program}) was not found",
            label = label,
            program = program,
        )
    }

    /// The environment variable `var` moves what the CLI writes away from
    /// where acm reads.
    pub fn plugin_cli_moved(var: &str, program: &str) -> Text {
        text!(
            "環境変数 {var} が設定されていて、CLI({program})が書く場所と acm が読む場所が食い違うため、acm では更新できません",
            "acm cannot update it because the environment variable {var} is set, so the CLI ({program}) writes somewhere other than where acm reads",
            var = var,
            program = program,
        )
    }

    /// The plugin's key holds characters acm does not pass to a CLI.
    pub fn plugin_bad_key() -> Text {
        text!(
            "プラグインの名前に使えない文字が含まれるため、acm では更新できません",
            "acm cannot update it because the plugin’s name holds characters acm does not pass to the CLI"
        )
    }

    // ---- any method ------------------------------------------------------------------

    /// An item inside a plugin.
    pub fn via_plugin() -> Text {
        text!(
            "プラグインに含まれるため、プラグインごと更新します",
            "It comes with a plugin, so it is updated together with the plugin"
        )
    }

    /// An asset acm moved aside (disabled).
    pub fn stashed() -> Text {
        text!(
            "退避している間は更新できません",
            "acm cannot update it while it is moved aside"
        )
    }
}

/// What a check asks over the network, said before it runs. One clause
/// each, without an end.
pub mod network {
    use super::*;

    /// The lock-file skills: `n` requests to GitHub's API.
    pub fn github(n: u32) -> Text {
        if n == 1 {
            text!(
                "GitHub(api.github.com)に 1 回問い合わせます",
                "acm asks GitHub (api.github.com) once"
            )
        } else {
            text!(
                "GitHub(api.github.com)に {n} 回問い合わせます",
                "acm asks GitHub (api.github.com) {n} times",
                n = n,
            )
        }
    }

    /// A git working tree: git asks its remote at `host` (user info and
    /// path left out), or a remote acm did not read.
    pub fn git(host: Option<&str>) -> Text {
        match host.map(name).filter(|h| !h.is_empty()) {
            Some(host) => text!(
                "git が {host} に問い合わせます(acm の許可リストの外です)",
                "git asks {host} (outside acm’s allow list)",
                host = host,
            ),
            None => text!(
                "git がリモートに問い合わせます(acm の許可リストの外です)",
                "git asks its remote (outside acm’s allow list)"
            ),
        }
    }

    /// A plugin: compared with the local copy of its marketplace.
    pub fn local_copy() -> Text {
        text!(
            "手元の marketplace の写しと比べます(通信しません)",
            "acm compares it with the local copy of the marketplace (no network)"
        )
    }
}

/// What a plugin's check compared, shown with its result. One clause
/// each, without an end; the date of the copy is a field of its own.
pub mod note {
    use super::*;

    /// The local copy of the marketplace names another version than the
    /// installed one (it may be older: “different”, not “newer”).
    pub fn plugin_copy_differs() -> Text {
        text!(
            "手元の marketplace の写しには、違う版があります",
            "The local copy of the marketplace has a different version"
        )
    }

    /// The local copy names the installed version (it may be out of date,
    /// so this is not “up to date”).
    pub fn plugin_copy_same() -> Text {
        text!(
            "手元の marketplace の写しでは、違う版は見つかりません(写しが古いこともあります)",
            "The local copy of the marketplace shows no different version (the copy may be out of date)"
        )
    }
}

/// Why the last check of an asset failed, from the code `updates.json`
/// stores (an [`UpdateCode`], `not_found`, or one a newer acm wrote). One
/// clause without an end; the screen shows it after its own “could not
/// check”.
pub fn check_problem(method: UpdateMethod, code: &str) -> Text {
    if code == "not_found" {
        return match method {
            UpdateMethod::SkillLock => text!(
                "GitHub に取得元のリポジトリか ref が見つかりません(非公開か、削除された可能性があります)",
                "GitHub did not find the source repository or its ref (it may be private or deleted)"
            ),
            UpdateMethod::Git => text!(
                "リモートのリポジトリが見つかりません",
                "The remote repository was not found"
            ),
            _ => text!(
                "手元の marketplace の写しに、このプラグインが見つかりません",
                "This plugin was not found in the local copy of its marketplace"
            ),
        };
    }
    let Some(code) = UpdateCode::parse(code) else {
        return text!("確認に失敗しました", "The check failed");
    };
    match code {
        UpdateCode::RateLimited => text!(
            "GitHub の回数の上限に達しています",
            "GitHub’s rate limit is used up"
        ),
        UpdateCode::FetchFailed => match method {
            UpdateMethod::SkillLock => {
                text!(
                    "GitHub に接続できませんでした",
                    "Could not connect to GitHub"
                )
            }
            UpdateMethod::Git => text!(
                "git がリモートに接続できませんでした",
                "git could not connect to the remote"
            ),
            _ => text!("接続できませんでした", "Could not connect"),
        },
        UpdateCode::TooLarge => match method {
            UpdateMethod::SkillLock => text!(
                "取得元のファイル一覧が大きすぎます",
                "The file list of the source is too large"
            ),
            _ => text!(
                "読み取るものが大きすぎます",
                "There is too much for acm to read"
            ),
        },
        UpdateCode::FolderMissing => text!(
            "取得元に、この skill のフォルダーが見つかりません",
            "This skill’s folder was not found in the source"
        ),
        UpdateCode::UpstreamChanged => upstream_changed(),
        UpdateCode::RemoteMoved => text!(
            "確認の後に、リモートが先へ進みました",
            "The remote moved on after the check"
        ),
        UpdateCode::GitDirty => text!(
            "追跡しているファイルに未コミットの変更があります",
            "Tracked files have uncommitted changes"
        ),
        UpdateCode::GitDetached => text!(
            "HEAD が枝の上にありません(分離 HEAD)",
            "HEAD is not on a branch (detached HEAD)"
        ),
        UpdateCode::GitNoUpstream => text!(
            "枝に追跡先(upstream)がありません",
            "The branch has no upstream"
        ),
        UpdateCode::GitLocalUpstream => text!(
            "枝の追跡先が手元の枝です",
            "The branch tracks another local branch"
        ),
        UpdateCode::GitUpstreamGone => text!(
            "リモートに追跡先の枝がありません",
            "The remote no longer has the upstream branch"
        ),
        UpdateCode::GitDiverged => text!(
            "履歴が分かれているため、早送りできません",
            "The histories have diverged, so it cannot fast-forward"
        ),
        UpdateCode::GitAhead => text!(
            "手元の枝がリモートより先に進んでいます",
            "The local branch is ahead of the remote"
        ),
        UpdateCode::GitAuth => text!(
            "git が認証を求めたため、止めました",
            "acm stopped because git asked for credentials"
        ),
        UpdateCode::GitTimeout => text!(
            "git が時間内に終わらなかったため、止めました",
            "acm stopped git because it did not finish in time"
        ),
        UpdateCode::GitUnsafeDir => text!(
            "git がこのリポジトリの持ち主を信頼していません(safe.directory)",
            "git does not trust the owner of this repository (safe.directory)"
        ),
        UpdateCode::GitLocked => text!(
            "別の git がこのリポジトリで動いています(index.lock があります)",
            "Another git process is working in this repository (index.lock exists)"
        ),
        UpdateCode::GitMissing => text!("git が見つかりません", "git was not found"),
        UpdateCode::GitTooOld => text!(
            "git が古すぎます(2.40 以上が要ります)",
            "git is too old (acm needs 2.40 or later)"
        ),
        UpdateCode::GitFailed => text!("git が失敗しました", "git failed"),
        UpdateCode::GitLfs => text!(
            "更新に Git LFS のファイルが含まれます",
            "The update includes Git LFS files"
        ),
        UpdateCode::GitGitlink => text!(
            "更新で submodule が変わります",
            "The update changes a submodule"
        ),
        UpdateCode::GitSymlink => text!(
            "更新でリンクが入ります",
            "The update brings in a symbolic link"
        ),
        UpdateCode::GitFilter => text!(
            "更新するファイルに、LFS のほかの git の filter が設定されています",
            "Files the update changes use a git filter other than LFS"
        ),
        UpdateCode::GitShallow => text!("浅いクローン(shallow clone)です", "It is a shallow clone"),
        UpdateCode::CliRefusedCommand => text!(
            "marketplace が宣言したコマンドの承認が要ります",
            "The marketplace declares a command that needs your approval"
        ),
        UpdateCode::NotUpdatable => {
            text!("acm では更新できません", "acm cannot update it")
        }
        UpdateCode::NotRestorable => {
            text!("acm では戻せません", "acm cannot restore it")
        }
    }
}

/// The source changed between two of acm's requests (a blob does not
/// match the file list, even when fetched again).
pub fn upstream_changed() -> Text {
    text!(
        "取得の間に上流が変わりました",
        "The source changed while acm was fetching it"
    )
}

/// Why acm makes no plan for a lock-file skill: the lines of
/// `UpdateError::Refused`, each a clause the problem ends (`。` / `.`).
/// `p` is a path inside the skill folder as the source names it (`/`);
/// names a source gives are refused by `update::names::BadName::text`.
pub mod refuse {
    use super::*;

    /// A file list entry is a symbolic link (mode 120000).
    pub fn symlink(p: &str) -> Text {
        text!(
            "取得元の {p} はリンクのため、acm では更新しません",
            "acm does not update it because {p} in the source is a symbolic link",
            p = name(p),
        )
    }

    /// A file list entry is a submodule (mode 160000, type commit).
    pub fn submodule(p: &str) -> Text {
        text!(
            "取得元の {p} は submodule のため、acm では更新しません",
            "acm does not update it because {p} in the source is a submodule",
            p = name(p),
        )
    }

    /// A file list entry of another mode.
    pub fn mode(p: &str, mode: &str) -> Text {
        text!(
            "取得元の {p} は acm が扱わない種類(mode {mode})のため、acm では更新しません",
            "acm does not update it because {p} in the source is of a kind acm does not handle (mode {mode})",
            p = name(p),
            mode = name(mode),
        )
    }

    /// Two paths that differ only in case (`a` and `b`, either from the
    /// source or one of them local).
    pub fn case_clash(a: &str, b: &str) -> Text {
        text!(
            "{a} と {b} は大文字と小文字だけが違うため、acm では更新しません",
            "acm does not update it because {a} and {b} differ only in case",
            a = name(a),
            b = name(b),
        )
    }

    /// A path whose case only changes between the versions.
    pub fn case_change(old: &str, new: &str) -> Text {
        text!(
            "{old} が {new} に、大文字と小文字だけ変わるため、acm では更新しません",
            "acm does not update it because {old} becomes {new}, a change of case only",
            old = name(old),
            new = name(new),
        )
    }

    /// A path more than `max` folders deep.
    pub fn too_deep(p: &str, max: usize) -> Text {
        text!(
            "{p} はフォルダーの深さが {max} 段を超えるため、acm では更新しません",
            "acm does not update it because {p} is more than {max} folders deep",
            p = name(p),
            max = max,
        )
    }

    /// A path longer than `max` characters.
    pub fn path_too_long(p: &str, max: usize) -> Text {
        text!(
            "{p} はパスが {max} 文字を超えるため、acm では更新しません",
            "acm does not update it because the path {p} is longer than {max} characters",
            p = name(p),
            max = max,
        )
    }

    /// A path acm never writes (`.env`, `.env.*`).
    pub fn credentials(p: &str) -> Text {
        text!(
            "{p} は認証情報の可能性があるため、acm では更新しません",
            "acm does not update it because {p} may hold credentials",
            p = name(p),
        )
    }

    /// A Git LFS pointer instead of the file.
    pub fn lfs_pointer(p: &str) -> Text {
        text!(
            "{p} は Git LFS のファイルのため、acm では更新しません",
            "acm does not update it because {p} is a Git LFS file",
            p = name(p),
        )
    }

    /// A file larger than `mb` MB.
    pub fn file_too_large(p: &str, mb: u64) -> Text {
        text!(
            "{p} が {mb} MB を超えるため、acm では更新しません",
            "acm does not update it because {p} is larger than {mb} MB",
            p = name(p),
            mb = mb,
        )
    }

    /// More files change than acm updates at once.
    pub fn too_many_files(n: usize, max: usize) -> Text {
        text!(
            "変わるファイルが {n} 件あり、上限の {max} 件を超えるため、acm では更新しません",
            "acm does not update it because {n} files change, more than the limit of {max}",
            n = n,
            max = max,
        )
    }

    /// The old and new contents add up to more than `mib` MiB.
    pub fn too_many_bytes(mib: u64) -> Text {
        text!(
            "変わる内容の合計が {mib} MiB を超えるため、acm では更新しません",
            "acm does not update it because the changes add up to more than {mib} MiB",
            mib = mib,
        )
    }

    /// GitHub cut the file list short (`truncated`), or it is over acm's
    /// limit.
    pub fn list_too_large() -> Text {
        text!(
            "取得元のファイル一覧が大きすぎるため、acm では更新しません",
            "acm does not update it because the file list of the source is too large"
        )
    }

    /// The skill's folder (`p`, its path in the repository) is not in the
    /// file list.
    pub fn folder_missing(p: &str) -> Text {
        text!(
            "取得元に {p} が見つかりません",
            "{p} was not found in the source",
            p = name(p),
        )
    }

    /// GitHub answered 404 for the source.
    pub fn repo_not_found() -> Text {
        text!(
            "GitHub に取得元のリポジトリか ref が見つかりません(非公開か、削除された可能性があります)",
            "GitHub did not find the source repository or its ref (it may be private or deleted)"
        )
    }

    /// The network failed (`host`: the one acm asked).
    pub fn fetch_failed(host: &str) -> Text {
        text!(
            "{host} に接続できませんでした",
            "Could not connect to {host}",
            host = name(host),
        )
    }

    /// The tree built again from the file list does not have the source's
    /// sha.
    pub fn tree_mismatch() -> Text {
        text!(
            "取得したファイル一覧が、取得元の tree の sha と一致しないため、acm では更新しません",
            "acm does not update it because the file list it fetched does not match the tree sha of the source"
        )
    }

    /// The new `SKILL.md` has no frontmatter `name` or `description`.
    pub fn skill_md_invalid() -> Text {
        text!(
            "新しい版の SKILL.md に name か description が無いため、acm では更新しません",
            "acm does not update it because the new SKILL.md has no name or no description"
        )
    }

    /// The new version renames the skill (the disabled marks work by name).
    pub fn skill_renamed(old: &str, new: &str) -> Text {
        text!(
            "新しい版で skill の名前が「{old}」から「{new}」に変わるため、acm では更新しません(無効の印は名前で効くため)",
            "acm does not update it because the new version renames the skill from “{old}” to “{new}” (acm’s disabled marks work by name)",
            old = name(old),
            new = name(new),
        )
    }

    /// The lock file has no entry `key` (any more).
    pub fn lock_entry_missing(key: &str) -> Text {
        text!(
            "ロックファイルに「{key}」の記録がありません",
            "The lock file has no record of “{key}”",
            key = name(key),
        )
    }

    /// The edit of the lock file would change more than its three values.
    pub fn lock_edit_unsafe() -> Text {
        text!(
            "ロックファイルを書き換えると、skillFolderHash・updatedAt・commit のほかまで変わってしまうため、acm では更新しません",
            "acm does not update it because rewriting the lock file would change more than skillFolderHash, updatedAt and commit"
        )
    }

    /// The lock file would not be strict JSON after the edit.
    pub fn lock_not_json() -> Text {
        text!(
            "書き換えた後のロックファイルが JSON として正しくならないため、acm では更新しません",
            "acm does not update it because the lock file would not be valid JSON after the change"
        )
    }
}

/// What the confirmation screen says about an update plan: one clause or
/// sentence each, without an end.
pub mod caution {
    use super::*;

    /// The skills tool writes the whole lock file without a lock.
    pub fn no_skills_cli() -> Text {
        text!(
            "skills CLI を同時に動かさないでください",
            "Do not run the skills CLI at the same time"
        )
    }

    /// Files the person changed (listed apart) are overwritten.
    pub fn overwrites_local() -> Text {
        text!(
            "手元で変えたファイルを、新しい版で上書きします(バックアップから戻せます)",
            "acm overwrites files you changed with the new version (they can be restored from the backup)"
        )
    }

    /// Files the person added, or changed and the source no longer has,
    /// stay (listed apart).
    pub fn keeps_local() -> Text {
        text!(
            "手元で足したファイルと、上流で消えたが手元で変えたファイルは、そのまま残します",
            "acm keeps the files you added, and the files you changed that the source no longer has"
        )
    }

    /// The previous version's file list could not be fetched (404).
    pub fn previous_unknown() -> Text {
        text!(
            "以前の版のファイル一覧を取得できなかったため(履歴が書き換えられた可能性があります)、手元で変えたファイルを見分けられません。ファイルは 1 件も消しません",
            "acm could not fetch the file list of the previous version (its history may have been rewritten), so it cannot tell which files you changed. It does not delete any file"
        )
    }

    /// Harnesses that hold their own copy of the skill (no link, no
    /// `installMode`) do not get the update.
    pub fn copies_elsewhere(harnesses: &[crate::model::HarnessId]) -> Text {
        text!(
            "{harnesses} には skill の写しが置かれているため、この更新は届きません",
            "The update does not reach {harnesses}, which keep their own copy of the skill",
            harnesses = crate::text::list(harnesses, Sep::Dot),
        )
    }

    /// Files that can run are added or changed.
    pub fn executables() -> Text {
        text!(
            "実行できるファイルが増えるか変わります。acm はそれを実行しません",
            "Files that can run are added or changed. acm does not run them"
        )
    }

    /// The harnesses read the folder while it is written.
    pub fn mixed_moment() -> Text {
        text!(
            "書き換えている短いあいだ、ハーネスが新旧の混ざった skill を読むことがあります",
            "For a moment while acm writes the files, a harness may read a mix of the old and new versions"
        )
    }
}

/// What an update plan fetches (`NetworkUse.what`), one noun phrase each.
pub mod fetch {
    use super::*;

    /// The source's file list (one request per repository and ref).
    pub fn file_list() -> Text {
        text!("取得元のファイル一覧", "The file list of the source")
    }

    /// The file list of the version installed now (by its tree sha).
    pub fn previous_list() -> Text {
        text!(
            "以前の版のファイル一覧",
            "The file list of the previous version"
        )
    }

    /// The files that changed, pinned to the commit.
    pub fn changed_files() -> Text {
        text!(
            "変わったファイル(コミットに固定し、中身をファイル一覧と照合します)",
            "The files that changed (pinned to the commit, each checked against the file list)"
        )
    }
}

/// The command the person can run themselves when acm does not update an
/// asset (`UpdateInfo.manual`). Not translated, and written for
/// PowerShell: a path under the home starts with `$HOME` (never `~`, which
/// `cmd.exe` does not expand), a path is in double quotes with
/// PowerShell's special characters escaped, and an argument other than a
/// plain name is in single quotes.
pub mod manual {
    use std::path::Path;

    use crate::scan::util::Display;

    /// Characters an argument may hold without quotes.
    fn plain_arg(s: &str) -> bool {
        !s.is_empty()
            && !s.starts_with(['-', '@'])
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._@+=:/-".contains(c))
    }

    /// `s` as one PowerShell argument.
    pub fn arg(s: &str) -> String {
        if plain_arg(s) {
            return s.to_string();
        }
        let mut out = String::from("'");
        for c in s.chars() {
            // Every single quote PowerShell knows ends the string unless doubled.
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                out.push(c);
            }
            out.push(c);
        }
        out.push('\'');
        out
    }

    /// `p` as a PowerShell path in double quotes: `$HOME\…` under `home`,
    /// else as it is, with `\` separators.
    pub fn path(home: &Path, p: &Path) -> String {
        let shown = Display::new(home).path(p);
        let (head, rest) = match shown.strip_prefix('~') {
            Some(rest) => ("$HOME", rest),
            None => ("", shown.as_str()),
        };
        let mut out = String::from("\"");
        out.push_str(head);
        for c in rest.chars() {
            match c {
                '/' => out.push('\\'),
                // Expanded or ending the string inside double quotes.
                '$' | '`' | '"' | '\u{201C}' | '\u{201D}' | '\u{201E}' => {
                    out.push('`');
                    out.push(c);
                }
                _ => out.push(c),
            }
        }
        out.push('"');
        out
    }

    /// A lock-file skill: the skills tool updates the one global skill.
    pub fn skill_lock(skill: &str) -> String {
        format!("npx skills update {} -g", arg(skill))
    }

    /// A git working tree (`toplevel`): a fast-forward pull, which runs the
    /// repository's hooks.
    pub fn git(home: &Path, toplevel: &Path) -> String {
        format!("git -C {} pull --ff-only", path(home, toplevel))
    }

    /// A Claude Code plugin (`name@marketplace`) of the user's scope.
    pub fn claude_plugin(key: &str) -> String {
        format!("claude plugin update {} --scope user", arg(key))
    }

    /// A Copilot plugin (`name@marketplace`).
    pub fn copilot_plugin(key: &str) -> String {
        format!("copilot plugin update {}", arg(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn github_counts_are_their_own_sentences() {
        assert_eq!(
            network::github(1).en(),
            "acm asks GitHub (api.github.com) once"
        );
        assert_eq!(
            network::github(3).en(),
            "acm asks GitHub (api.github.com) 3 times"
        );
        assert_eq!(
            network::github(3).ja(),
            "GitHub(api.github.com)に 3 回問い合わせます"
        );
        assert_eq!(
            network::git(Some("github.com")).en(),
            "git asks github.com (outside acm’s allow list)"
        );
        assert_eq!(
            network::git(Some("")).en(),
            "git asks its remote (outside acm’s allow list)"
        );
    }

    #[test]
    fn every_code_has_its_own_problem() {
        let mut seen = std::collections::BTreeSet::new();
        for c in UpdateCode::ALL {
            let t = check_problem(UpdateMethod::Git, c.as_str());
            assert!(seen.insert(t.en().to_string()), "{c:?}: {}", t.en());
            assert_ne!(t.en(), "The check failed", "{c:?}");
        }
        assert_eq!(
            check_problem(UpdateMethod::SkillLock, "from_a_newer_acm").en(),
            "The check failed"
        );
        assert!(
            check_problem(UpdateMethod::SkillLock, "not_found")
                .en()
                .contains("private or deleted")
        );
    }

    #[test]
    fn source_names_are_cut_to_one_line() {
        let long = format!("a\u{202E}b\nc{}", "x".repeat(400));
        let t = refuse::symlink(&long);
        assert!(!t.en().contains('\u{202E}') && !t.en().contains('\n'));
        assert!(t.en().chars().count() < 260, "{}", t.en());
    }

    #[test]
    fn manual_commands_are_for_powershell() {
        let home = Path::new(r"C:\h");
        assert_eq!(
            manual::git(home, Path::new(r"C:\h\src\my skills")),
            r#"git -C "$HOME\src\my skills" pull --ff-only"#
        );
        assert_eq!(
            manual::git(home, Path::new(r"D:\r\a$b`c")),
            r#"git -C "D:\r\a`$b``c" pull --ff-only"#
        );
        assert_eq!(manual::skill_lock("pdf"), "npx skills update pdf -g");
        assert_eq!(manual::skill_lock("it's"), "npx skills update 'it''s' -g");
        assert_eq!(manual::arg("-rf"), "'-rf'");
        assert_eq!(
            manual::claude_plugin("demo@market"),
            "claude plugin update demo@market --scope user"
        );
        assert_eq!(
            manual::copilot_plugin("demo@market"),
            "copilot plugin update demo@market"
        );
    }
}
