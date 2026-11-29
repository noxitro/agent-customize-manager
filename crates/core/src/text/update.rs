//! The sentences of the updates (P5) that the list and the detail show for
//! every method, written once here (the update methods and the overlay of
//! the stored checks use them):
//!
//! - [`reason`]: why acm does not check an asset, or cannot update it
//!   (`UpdateInfo.reason`, decided by the scan);
//! - [`network`]: what a check asks over the network, said before it runs
//!   (`UpdateInfo.network`), and [`note`]: what a plugin's check compared
//!   (`UpdateInfo.note`);
//! - [`check_problem`]: why the last check failed, made again from the code
//!   `updates.json` stores (`UpdateInfo.problem`, `FailedCheck.problem`);
//! - [`manual`]: the command the person can run themselves
//!   (`UpdateInfo.manual`), not translated.
//!
//! The sentences of one method's plan (why a lock-file skill gets no plan,
//! the cautions of its confirmation screen) are written where the plan is
//! made ([`crate::update::lock`]).
//!
//! Dates and times are never part of a sentence (no `{date}`, no
//! `{time}`): they travel as ISO 8601 fields (`checkedAt`,
//! `rateLimitedUntil`, `copyDate`, ...) and the screen writes them in its
//! own language and time zone. Names that come from a source are cut to
//! one short line first.

use crate::market::text::line;
use crate::model::{Scope, UpdateCode, UpdateMethod};
use crate::text;
use crate::text::Text;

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

    /// The canonical skill folder holds a `.git`.
    pub fn lock_folder_git() -> Text {
        text!(
            "skill のフォルダーに .git があるため(git で管理されているため)、acm では更新できません",
            "acm cannot update it because its skill folder holds a .git (git manages it)"
        )
    }

    // ---- git working trees -------------------------------------------------------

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

    /// A partial clone (`git clone --filter=…`): git would fetch the
    /// objects it lacks from the remote on its own.
    pub fn git_partial() -> Text {
        text!(
            "部分クローン(--filter で作ったクローン)のため、acm では確かめません(足りないオブジェクトを git がリモートから勝手に取得し、.git に書くため)",
            "acm does not check it because it is a partial clone (made with --filter): git would fetch missing objects from the remote on its own and write them to .git"
        )
    }

    /// The working tree's path holds characters acm cannot pass to git as
    /// they are (not valid Unicode).
    pub fn git_path_not_unicode() -> Text {
        text!(
            "作業ツリーのパスに git へそのまま渡せない文字があるため、acm では更新できません",
            "acm cannot update it because the path of its working tree holds characters acm cannot pass to git as they are"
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

    /// A Copilot plugin from a folder marketplace (`directory`): Copilot's
    /// CLI may clear such copies on any command, its update included (seen
    /// in stage 1; not reproduced with 1.0.114 in a fake home, docs/PLAN.md).
    pub fn copilot_directory() -> Text {
        text!(
            "directory の marketplace から入れたプラグインのため、acm では確かめられません(Copilot の CLI は、どのコマンドでもこの種のプラグインの写しを片付けることがあります)",
            "acm cannot check it because it was installed from a directory marketplace (Copilot’s CLI may clear the copies of such plugins on any command)"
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

    /// The installed record has no version: acm could not tell what the
    /// CLI's update did.
    pub fn plugin_no_version() -> Text {
        text!(
            "入っているプラグインの版が分からず、更新の結果を確かめられないため、acm では更新できません",
            "acm cannot update it because the installed plugin has no version, so acm could not check the result"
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

    /// A git working tree whose remote is a folder on this computer.
    pub fn git_local() -> Text {
        text!(
            "git がこのパソコンのリポジトリを読みます(通信しません)",
            "git reads a repository on this computer (no network)"
        )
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
            "手元の marketplace の写しと同じ版です(写しが古いことがあります)",
            "It has the same version as the local copy of the marketplace (the copy may be out of date)"
        )
    }

    /// The local copy does not tell the plugin's version (its source is not
    /// a folder of the copy, or no version is written).
    pub fn plugin_no_way() -> Text {
        text!(
            "手元の marketplace の写しでは確かめられません。公式の CLI が更新するときに確かめます",
            "acm cannot check it against the local copy of the marketplace. The official CLI checks this when it updates the plugin"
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

/// The asset is at the newest version already (a plan has nothing to do).
pub fn already_latest() -> Text {
    text!("すでに最新です", "It is already up to date")
}

/// A git update (P5c): why acm makes no plan, what the confirmation says
/// besides the commits and files, and what the result says. Paths come in
/// the `~` form; names of files and skills from the repository are cut to
/// one line by the caller. One clause each, without an end.
pub mod git_plan {
    use super::*;

    /// At most this many names in one sentence; the rest is counted.
    pub const MAX_NAMES: usize = 10;

    /// `names` joined, at most [`MAX_NAMES`] of them, then how many more.
    pub fn names(all: &[String]) -> Text {
        let shown: Vec<String> = all.iter().take(MAX_NAMES).map(|n| name(n)).collect();
        let list = text::list(&shown, text::Sep::Comma);
        match all.len().saturating_sub(MAX_NAMES) {
            0 => list,
            more => text!(
                "{list} ほか {more} 件",
                "{list} and {more} more",
                list = list,
                more = more,
            ),
        }
    }

    // ---- why no plan --------------------------------------------------------------

    /// What stops a plan, by its code (those a check stores have their own
    /// sentences in `crate::update::git::code_text`).
    pub fn refused(code: UpdateCode) -> Option<Text> {
        Some(match code {
            UpdateCode::GitSymlink => text!(
                "更新でシンボリックリンクが入るため、acm では更新しません",
                "acm does not update it because the update brings in a symbolic link"
            ),
            UpdateCode::GitGitlink => text!(
                "更新で submodule が変わるため、acm では更新しません",
                "acm does not update it because the update changes a submodule"
            ),
            UpdateCode::GitLfs => text!(
                "更新に Git LFS のファイルが含まれるため、acm では更新しません",
                "acm does not update it because the update includes Git LFS files"
            ),
            UpdateCode::GitFilter => text!(
                "更新するファイルに LFS のほかの git の filter が設定されていて、取り出すときにプログラムが動くため、acm では更新しません",
                "acm does not update it because files the update changes use a git filter other than LFS, which would run a program when they are checked out"
            ),
            UpdateCode::GitAhead => text!(
                "手元の枝がリモートより先に進んでいて、早送りするものがないため、acm では更新しません",
                "acm does not update it because the local branch is ahead of the remote, so there is nothing to fast-forward"
            ),
            UpdateCode::RemoteMoved => text!(
                "取得している間にリモートが動きました",
                "The remote moved while git was fetching from it"
            ),
            UpdateCode::TooLarge => text!(
                "git の出力が acm の読む上限を超えたため、更新の全体を確かめられません",
                "git printed more than acm reads, so acm cannot check the whole update"
            ),
            _ => return None,
        })
    }

    /// A path of the update is too long to pass to git within the length
    /// of a command line on Windows.
    pub fn path_too_long() -> Text {
        text!(
            "更新に、Windows のコマンドラインで git に渡せないほど長いパスがあるため、acm では確かめられません",
            "acm cannot check the update because one of its paths is too long to pass to git on a Windows command line"
        )
    }

    /// The working tree the scan found is not where the asset's folder is.
    pub fn not_in_tree() -> Text {
        text!(
            "skill のフォルダーが、見つけた作業ツリーの中にないため、acm では更新できません",
            "acm cannot update it because its folder is not inside the working tree acm found"
        )
    }

    /// A file name from the repository that is not valid Unicode (acm
    /// could not pass it back to git as it is).
    pub fn name_not_unicode() -> Text {
        text!(
            "更新に、acm がそのまま扱えない名前のファイルがあるため、acm では確かめられません",
            "acm cannot check the update because a file in it has a name acm cannot handle as it is"
        )
    }

    /// The working tree holds a folder that acm or a harness uses (`p`, `~`
    /// form), found again right before the plan or the command.
    pub fn toplevel_holds(p: &str) -> Text {
        text!(
            "作業ツリーの中に acm かハーネスの置き場所({p})があるため、acm では更新しません",
            "acm does not update it because its working tree holds a folder that acm or a harness uses ({p})",
            p = p,
        )
    }

    /// The update brings two names (`a`, `b`) that differ only in case.
    pub fn case_only(a: &str, b: &str) -> Text {
        let (a, b) = (name(a), name(b));
        text!(
            "更新に、大文字と小文字だけが違う名前(「{a}」と「{b}」)があり、Windows では 1 つのファイルになるため、acm では更新しません",
            "acm does not update it because the update has names that differ only in case (“{a}” and “{b}”), which are one file on Windows",
            a = a,
            b = b,
        )
    }

    /// Folders on the way to files the update writes are links or
    /// junctions (named in the paths).
    pub fn through_links() -> Text {
        text!(
            "更新で書き換えるファイルへの途中のフォルダーがリンクかジャンクションで、git がそれをたどって作業ツリーの外に書くため、acm では更新しません",
            "acm does not update it because folders on the way to files the update writes are links or junctions, and git would follow them and write outside the working tree"
        )
    }

    /// acm's empty folder for hooks (`~/.acm/no-hooks`) is not an empty
    /// folder of its own: a hook there could run.
    pub fn no_hooks_folder() -> Text {
        text!(
            "フックを探させる acm の空のフォルダー(~/.acm/no-hooks)が空のフォルダーではないため、git を起動しません(中のものがフックとして動くおそれがあります)",
            "acm does not start git because its empty folder for hooks (~/.acm/no-hooks) is not an empty folder (what is in it could run as a hook)"
        )
    }

    // ---- what the confirmation says ---------------------------------------------------

    /// git rewrites the working tree at `p` that the links point into.
    pub fn rewrites_link_target(p: &str) -> Text {
        text!(
            "リンク先の実体がある作業ツリー({p})を git が書き換えます。同じ実体を読むハーネスすべてに及びます",
            "git rewrites the working tree that the links point into ({p}). It affects every harness that reads it",
            p = p,
        )
    }

    /// The fetch of the plan already wrote objects, before the person
    /// confirmed anything.
    pub fn fetched() -> Text {
        text!(
            "この計画を作るために、git が新しいコミットをすでに取得しました(.git/objects に書いただけで、枝・ファイル・ほかの ref は変わっていません)",
            "To make this plan, git already fetched the new commits (it wrote to .git/objects only; no branch, file or other ref changed)"
        )
    }

    /// What the plan's fetch got from the remote (`NetworkUse.what`).
    pub fn fetched_what() -> Text {
        text!(
            "新しいコミット(この計画を作るときに取得済み。適用では通信しません)",
            "The new commits (already fetched while making this plan; applying it uses no network)"
        )
    }

    /// The repository has hooks (`list`), which acm does not run.
    pub fn hooks(list: &Text) -> Text {
        text!(
            "このリポジトリにはフック({list})がありますが、acm は動かしません(手で git pull をすると動きます)",
            "This repository has hooks ({list}); acm does not run them (a git pull of your own would)",
            list = list,
        )
    }

    /// Settings git follows that start programs or send it elsewhere
    /// (`list`: names with their scope).
    pub fn config(list: &Text) -> Text {
        text!(
            "git は次の設定に従って、プログラムを起動したり、ほかの場所につないだりします(値は出しません): {list}",
            "git follows these settings, which can start programs or send it elsewhere (their values are not shown): {list}",
            list = list,
        )
    }

    /// The SKILL.md at `p` gets another name.
    pub fn renamed(p: &str, old: &str, new: &str) -> Text {
        let (old, new) = (name(old), name(new));
        text!(
            "{p} の name が「{old}」から「{new}」に変わります(元の名前で無効にしている設定は効かなくなります)",
            "The name in {p} changes from “{old}” to “{new}” (settings that switch it off by its old name stop working)",
            p = p,
            old = old,
            new = new,
        )
    }

    /// The update deletes the SKILL.md at `p` (the skill goes away).
    pub fn removes_skill(p: &str) -> Text {
        text!(
            "更新で {p} が消えます(この skill は一覧から消えます)",
            "The update deletes {p} (the skill leaves the list)",
            p = p,
        )
    }

    /// Files that become executable (`list`).
    pub fn gains_exec(list: &Text) -> Text {
        text!(
            "実行できる印が付くファイル: {list}",
            "Files that become executable: {list}",
            list = list,
        )
    }

    /// Files that stop being executable (`list`).
    pub fn loses_exec(list: &Text) -> Text {
        text!(
            "実行できる印が外れるファイル: {list}",
            "Files that stop being executable: {list}",
            list = list,
        )
    }

    /// More files that can run than the list shows.
    pub fn more_executables(n: usize) -> Text {
        if n == 1 {
            text!(
                "実行できるファイルは、一覧のほかに {n} 件あります",
                "There is {n} more file that can run besides those listed",
                n = 1usize,
            )
        } else {
            text!(
                "実行できるファイルは、一覧のほかに {n} 件あります",
                "There are {n} more files that can run besides those listed",
                n = n,
            )
        }
    }

    /// Files here that are not tracked, in the way of files the update
    /// adds: git stops before it changes anything.
    pub fn untracked_in_the_way(list: &Text) -> Text {
        text!(
            "次のファイルは追跡されないまま手元にあり、更新で同じ名前のファイルが入ります。git は上書きせずに止まります: {list}",
            "Untracked files are where the update adds files with the same names; git stops without overwriting them: {list}",
            list = list,
        )
    }

    // ---- right before and after the command ---------------------------------------------

    /// The state of the working tree `p` could not be read (before or
    /// after the command).
    pub fn unreadable(p: &str) -> Text {
        text!(
            "作業ツリー {p} の状態を git で読めませんでした",
            "git could not read the state of the working tree {p}",
            p = p,
        )
    }

    /// The fast-forward stopped before it changed anything because files
    /// that are not tracked (some may be ignored) are in the way.
    pub fn merge_blocked() -> Text {
        text!(
            "追跡していないファイル(無視しているものを含む)を上書きすることになるため、git は早送りせずに止まりました。何も変わっていません",
            "git stopped without fast-forwarding because it would overwrite files that are not tracked (ignored ones included). Nothing changed"
        )
    }

    /// `git reset --keep` (the undo) stopped before it changed anything:
    /// a file it changes has a change of the person's (or git sees it as
    /// touched), or a file of theirs is where it puts one.
    pub fn reset_blocked() -> Text {
        text!(
            "変わるファイルに手元の変更(未コミットの変更・ステージした変更・追跡していないファイル)があるか、git がそのファイルを触られたものと見ているため、git は取り消さずに止まりました。何も変わっていません",
            "git stopped without undoing the update because files it would change have local changes (uncommitted, staged or untracked), or git sees them as touched. Nothing changed"
        )
    }

    /// The fast-forward (or its undo) failed with `code` and left `HEAD`
    /// where it was.
    pub fn command_failed_unchanged(code: i32) -> Text {
        text!(
            "git が終了コード {code} で失敗しました。HEAD は元のままです",
            "git failed with exit code {code}. HEAD is where it was",
            code = code,
        )
    }

    /// The command failed with `code`, and `HEAD` of `p` is now at `head`
    /// (7 digits).
    pub fn command_failed_moved(code: i32, p: &str, head: &str) -> Text {
        text!(
            "git が終了コード {code} で失敗しました。{p} の HEAD は {head} にあります",
            "git failed with exit code {code}. HEAD of {p} is at {head} now",
            code = code,
            p = p,
            head = head,
        )
    }

    /// After the command `HEAD` of `p` is not where it should be.
    pub fn head_elsewhere(p: &str, head: &str, want: &str) -> Text {
        text!(
            "git の実行の後、{p} の HEAD が {want} ではなく {head} にあります",
            "After git ran, HEAD of {p} is at {head}, not at {want}",
            p = p,
            head = head,
            want = want,
        )
    }

    /// After the command `HEAD` of `p` is not on the branch it was on.
    pub fn branch_elsewhere(p: &str, branch: &str) -> Text {
        let branch = name(branch);
        text!(
            "git の実行の後、{p} の HEAD が枝「{branch}」の上にありません",
            "After git ran, HEAD of {p} is not on the branch “{branch}”",
            p = p,
            branch = branch,
        )
    }

    /// A command acm stopped may have left the working tree `p` partway.
    pub fn left_partway(p: &str) -> Text {
        text!(
            "作業ツリー {p} が途中の状態のままで、.git/index.lock が残っていることがあります。acm はそれを消さず、何も直していません",
            "The working tree {p} may be left partway, with .git/index.lock still there. acm removes nothing and repairs nothing",
            p = p,
        )
    }

    /// After the update git shows changes in `n` tracked files (a caution:
    /// a change of the line-ending settings can cause this).
    pub fn dirty_after(n: usize) -> Text {
        if n == 1 {
            text!(
                "更新の後、追跡しているファイル {n} 件に変更があるように見えます(改行の設定が変わったときなどに起きます)",
                "After the update, git shows a change in {n} tracked file (a change of the line-ending settings can cause this)",
                n = 1usize,
            )
        } else {
            text!(
                "更新の後、追跡しているファイル {n} 件に変更があるように見えます(改行の設定が変わったときなどに起きます)",
                "After the update, git shows changes in {n} tracked files (a change of the line-ending settings can cause this)",
                n = n,
            )
        }
    }

    /// The command does not fit what acm plans (a broken record).
    pub fn not_a_plan_of_acm() -> Text {
        text!(
            "git のコマンドが acm の作る形ではありません",
            "The git command is not one acm makes"
        )
    }
}

/// The restore of a git update's backup (P5c, `crate::update::restore`):
/// its undo (`git reset --keep` back to the commit before the update) and,
/// for the backup of an undo, the update again (a fast-forward to the
/// commit after it). Why acm makes no plan, and what the confirmation says
/// besides the command. Paths come in the `~` form, commits in 7 digits;
/// names from the repository are cut to one line (lists by
/// [`git_plan::names`]). One clause each, without an end.
pub mod git_restore {
    use super::*;

    // ---- why no plan --------------------------------------------------------------

    /// The backup's record does not say where the git update was
    /// (`Backup.reason`, and the refusal of a plan).
    pub fn no_record() -> Text {
        text!(
            "バックアップの記録に git の更新の場所がないため、戻せません",
            "acm cannot restore it because the record of the backup does not say where the git update was"
        )
    }

    /// The working tree `p`, or its `.git` folder, is gone.
    pub fn tree_gone(p: &str) -> Text {
        text!(
            "作業ツリー {p} が無いため、戻せません",
            "acm cannot restore it because the working tree {p} is gone",
            p = p,
        )
    }

    /// Another git holds `.git/index.lock`.
    pub fn locked() -> Text {
        text!(
            "ほかの git が作業中のため(.git/index.lock があります)、戻しません",
            "acm does not restore it because another git process is running (.git/index.lock exists)"
        )
    }

    /// `HEAD` of `p` is not on `branch` any more (another branch, or
    /// detached).
    pub fn other_branch(p: &str, branch: &str) -> Text {
        let branch = name(branch);
        text!(
            "{p} の HEAD が枝「{branch}」の上にないため、戻せません",
            "acm cannot restore it because HEAD of {p} is not on the branch “{branch}” any more",
            p = p,
            branch = branch,
        )
    }

    /// Commits were added to the branch after the backup; `HEAD` is at
    /// `head` now.
    pub fn commits_after(head: &str) -> Text {
        text!(
            "このバックアップの後に枝にコミットが加わったため、戻せません(HEAD は {head} にあります)",
            "acm cannot restore it because commits were added to the branch after this backup (HEAD is at {head})",
            head = head,
        )
    }

    /// `HEAD` of `p` is at `head`, not at `want` where the backup left it
    /// (and not after it either).
    pub fn moved(p: &str, head: &str, want: &str) -> Text {
        text!(
            "{p} の HEAD が、このバックアップの時点の {want} ではなく {head} にあるため、戻せません",
            "acm cannot restore it because HEAD of {p} is at {head}, not at {want} where this backup left it",
            p = p,
            head = head,
            want = want,
        )
    }

    /// The commit `sha` the restore goes to is not in the repository.
    pub fn commit_gone(sha: &str) -> Text {
        text!(
            "戻す先のコミット {sha} がリポジトリに無いため、戻せません",
            "acm cannot restore it because the commit it goes to ({sha}) is not in the repository any more",
            sha = sha,
        )
    }

    /// The commit from before the update is not an ancestor of the one
    /// after it (the history was rewritten).
    pub fn not_in_history() -> Text {
        text!(
            "更新の前のコミットが、更新の後のコミットの履歴にないため、戻せません(履歴が書き換えられたようです)",
            "acm cannot restore it because the commit from before the update is not in the history of the one after it (the history seems to have been rewritten)"
        )
    }

    /// Files the undo changes have uncommitted changes (named in the
    /// paths).
    pub fn dirty_undo() -> Text {
        text!(
            "取り消しで変わるファイルに未コミットの変更があるため、戻しません(git reset --keep はそこで止まります)",
            "acm does not restore it because files the undo changes have uncommitted changes (git reset --keep would stop there)"
        )
    }

    /// git sees files the undo changes as touched since it last looked at
    /// them (named in the paths; their bytes may be the same): `--keep`
    /// would stop there. A `git status` of the person's own makes git look
    /// again.
    pub fn touched() -> Text {
        text!(
            "取り消しで変わるファイルを、git が最後に調べた後に触られたものと見ているため、戻しません(中身は同じかもしれませんが、git reset --keep はそこで止まります。作業ツリーで git status を実行すると、git が調べ直します)",
            "acm does not restore it because git sees files the undo changes as touched since it last looked at them (their contents may be the same, but git reset --keep would stop there; a git status in the working tree makes git look again)"
        )
    }

    /// Tracked files have uncommitted changes (named in the paths): the
    /// update is put back as it was made, on clean tracked files only.
    pub fn dirty_redo() -> Text {
        text!(
            "追跡しているファイルに未コミットの変更があるため、戻しません(早送りは、追跡しているファイルが綺麗なときだけ行います)",
            "acm does not restore it because tracked files have uncommitted changes (acm fast-forwards only while tracked files are clean)"
        )
    }

    /// The working tree holds a folder that acm or a harness uses (`p`, `~`
    /// form): git does not work in it.
    pub fn toplevel_holds(p: &str) -> Text {
        text!(
            "作業ツリーの中に acm かハーネスの置き場所({p})があるため、戻しません",
            "acm does not restore it because its working tree holds a folder that acm or a harness uses ({p})",
            p = p,
        )
    }

    /// Folders on the way to files the restore writes are links or
    /// junctions (named in the paths).
    pub fn through_links() -> Text {
        text!(
            "書き換えるファイルへの途中のフォルダーがリンクかジャンクションで、git がそれをたどって作業ツリーの外に書くため、戻しません",
            "acm does not restore it because folders on the way to files it writes are links or junctions, and git would follow them and write outside the working tree"
        )
    }

    /// Files that are not tracked are where the undo puts files back
    /// (named in the paths): `--keep` would overwrite an ignored one.
    pub fn in_the_way() -> Text {
        text!(
            "取り消しで戻るファイルの場所に、追跡していないファイルがあるため、戻しません(git は無視しているファイルを上書きします)",
            "acm does not restore it because files that are not tracked are where the undo puts files back (git would overwrite ignored ones)"
        )
    }

    /// Files the restore writes are Git LFS files (named in the paths).
    pub fn lfs() -> Text {
        text!(
            "書き戻すファイルに Git LFS のファイルが含まれるため、戻しません",
            "acm does not restore it because files it writes back are Git LFS files"
        )
    }

    /// Files the restore writes have a git filter other than LFS (named in
    /// the paths), which would run a program.
    pub fn filter() -> Text {
        text!(
            "書き戻すファイルに LFS のほかの git の filter が設定されていて、取り出すときにプログラムが動くため、戻しません",
            "acm does not restore it because files it writes back use a git filter other than LFS, which would run a program when they are checked out"
        )
    }

    // ---- what the confirmation says ---------------------------------------------------

    /// The undo moves `HEAD` of `branch` from `head` back to `target`.
    pub fn undo_moves(branch: &str, head: &str, target: &str) -> Text {
        let branch = name(branch);
        text!(
            "git reset --keep で、枝「{branch}」の HEAD を {head} から {target} に戻します。更新で入ったコミットは枝から外れますが、git の reflog に残ります",
            "git reset --keep moves HEAD of the branch “{branch}” back from {head} to {target}. The commits of the update leave the branch; git’s reflog keeps them",
            branch = branch,
            head = head,
            target = target,
        )
    }

    /// The update is put back: a fast-forward of `branch` from `head` to
    /// `target`, with the commits already here.
    pub fn redo_moves(branch: &str, head: &str, target: &str) -> Text {
        let branch = name(branch);
        text!(
            "枝「{branch}」を {head} から {target} へ、もう一度早送りします(コミットは手元にあるため、通信しません)",
            "git fast-forwards the branch “{branch}” from {head} to {target} again (the commits are here already, so no network is used)",
            branch = branch,
            head = head,
            target = target,
        )
    }

    /// The files that change (`list`).
    pub fn files(list: &Text) -> Text {
        text!(
            "変わるファイル: {list}",
            "Files that change: {list}",
            list = list,
        )
    }

    /// The undo keeps the person's changes in the files it does not change;
    /// what they staged is no longer staged.
    pub fn others_stay() -> Text {
        text!(
            "ほかのファイルの未コミットの変更は、作業ツリーにそのまま残ります(ステージした変更は、ステージから外れます)",
            "Uncommitted changes in other files stay in the working tree (staged changes become unstaged)"
        )
    }
}

/// A plugin update by an official CLI (P5d): why acm makes no plan, what
/// the confirmation says the CLI may change, bring and reach, and what the
/// check after the run finds. `prog` is the CLI's command (`claude`,
/// `copilot`), paths come in the `~` form, and names from a plugin's files
/// or the CLI's answer are cut to one line here. One clause each, without
/// an end.
pub mod plugin_plan {
    use super::*;

    // ---- why no plan --------------------------------------------------------------

    /// The scan has no installed record of the plugin.
    pub fn no_record() -> Text {
        text!(
            "入っているプラグインの記録が見つからないため、acm では更新できません",
            "acm cannot update it because it cannot find the installed plugin’s record"
        )
    }

    /// A harness whose plugins acm does not update with a CLI.
    pub fn other_harness() -> Text {
        text!(
            "このハーネスのプラグインは、acm では更新できません",
            "acm cannot update plugins of this harness"
        )
    }

    /// The file of the installed record (`p`) cannot be read.
    pub fn record_unreadable(p: &str) -> Text {
        text!(
            "{p} を読めないため、acm では更新できません",
            "acm cannot update it because it cannot read {p}",
            p = p,
        )
    }

    /// `p` holds no record of `key` in the user's scope.
    pub fn record_missing(p: &str, key: &str) -> Text {
        let key = name(key);
        text!(
            "{p} に「{key}」の user の範囲の記録が無いため、acm では更新できません",
            "acm cannot update it because {p} has no record of “{key}” in the user scope",
            p = p,
            key = key,
        )
    }

    /// `~/.acm/run` (`p`) is not acm's empty folder: the CLI is not
    /// started there.
    pub fn run_dir_unusable(p: &str) -> Text {
        text!(
            "CLI を起動するフォルダー({p})が acm の空のフォルダーではないため、CLI を起動しません",
            "acm does not start the CLI because the folder it starts in ({p}) is not an empty folder of acm’s own",
            p = p,
        )
    }

    // ---- cautions (what the new version may bring and what Copilot may
    // clear are said by the screen, from `UpdatePlanView.plugin`) -------------------

    /// Claude Code: acm passes no approval of a command the marketplace
    /// declares (no `-y`, no `--accept-command`).
    pub fn stops_for_command() -> Text {
        text!(
            "marketplace が宣言したコマンドの承認を CLI が求めたら、acm は承認せずに止めます",
            "If the CLI asks for your approval of a command the marketplace declares, acm does not approve it and stops"
        )
    }

    // ---- what the CLI is expected to rewrite (predicted) ----------------------------------

    /// Claude Code: the record of `key` in `p` (`installed_plugins.json`).
    pub fn claude_record(p: &str, key: &str) -> Text {
        let key = name(key);
        text!(
            "{p} の「{key}」の記録(version・installPath・lastUpdated・gitCommitSha)",
            "The record of “{key}” in {p} (version, installPath, lastUpdated, gitCommitSha)",
            p = p,
            key = key,
        )
    }

    /// Claude Code: a folder for the new version under `p`.
    pub fn claude_cache(p: &str) -> Text {
        text!(
            "新しい版のフォルダー({p} の下)。前の版のフォルダーには印(.orphaned_at)が付き、後で Claude Code が消します",
            "A folder for the new version (under {p}); the previous version’s folder gets a mark (.orphaned_at), and Claude Code deletes it later",
            p = p,
        )
    }

    /// Claude Code: the clone of a marketplace (`p`) may be pulled first.
    pub fn claude_copy(p: &str) -> Text {
        text!(
            "marketplace の写し({p})を、先に新しくすることがあります",
            "It may bring the local copy of the marketplace ({p}) up to date first",
            p = p,
        )
    }

    /// Copilot: the plugin's folder `p`.
    pub fn copilot_files(p: &str) -> Text {
        text!(
            "{p} の中身(新しい版のファイルに入れ替わります)",
            "The files in {p} (replaced by those of the new version)",
            p = p,
        )
    }

    /// Copilot: its copies of the marketplaces (under `p`), fetched again
    /// with git.
    pub fn copilot_copy(p: &str) -> Text {
        text!(
            "marketplace の写し({p} の下)を、git で取り直します",
            "It fetches its local copy of the marketplace again with git (under {p})",
            p = p,
        )
    }

    /// Copilot: its own records (`p`, `config.json`).
    pub fn copilot_config(p: &str) -> Text {
        text!(
            "{p}(Copilot の記録。acm は読みません)",
            "{p} (Copilot’s records; acm does not read it)",
            p = p,
        )
    }

    // ---- where the CLI connects (`NetworkUse.what`) -------------------------------------

    /// The marketplace's source.
    pub fn fetches() -> Text {
        text!(
            "CLI が marketplace と新しい版を取得します",
            "The CLI fetches the marketplace and the new version"
        )
    }

    /// An npm package (the plugin's source).
    pub fn npm() -> Text {
        text!(
            "CLI がプラグインのパッケージを取得します",
            "The CLI fetches the plugin’s package"
        )
    }

    /// Anthropic's servers. acm starts `claude` with
    /// `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` (`update::CLAUDE_ENV`);
    /// with it, no connection was seen when measured, but the CLI decides.
    pub fn anthropic() -> Text {
        text!(
            "Claude Code の CLI が接続することがあります(acm は、必要のない通信を止める CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 を付けて起動します。付けたときの実測では接続しませんでした)",
            "Claude Code’s CLI may connect to it (acm starts it with CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1, which stops the traffic it does not need; with it, no connection was seen when measured)"
        )
    }

    /// GitHub, for Copilot (it asks `gh` for the sign-in of github.com).
    pub fn copilot_github() -> Text {
        text!(
            "Copilot の CLI が接続することがあります(サインインを確かめるために gh を起動します)",
            "Copilot’s CLI may connect to it (it starts gh to check the sign-in)"
        )
    }

    /// The registry of the dependencies the new version names (npm's, which
    /// Bun uses by default too).
    pub fn dependencies() -> Text {
        text!(
            "CLI が依存のパッケージを取得することがあります(npm と Bun の既定の registry。npm や Bun の設定で、別の registry になることもあります)",
            "The CLI may fetch the dependencies (the default registry of npm and Bun; your npm or Bun settings may name another one)"
        )
    }

    /// The server of a shared folder the marketplace is kept in.
    pub fn share() -> Text {
        text!(
            "marketplace の共有フォルダーがあるコンピューターです。CLI がここから marketplace とプラグインを読みます",
            "The computer of the shared folder that holds the marketplace; the CLI reads the marketplace and the plugin from it"
        )
    }

    /// Where the marketplace or the plugin comes from is not one acm reads
    /// (a source acm does not know, or no entry of the plugin in a local
    /// copy acm reads).
    pub fn source_unknown() -> Text {
        text!(
            "CLI は marketplace とプラグインの取得元にも接続しますが、acm はその接続先の一部を読めませんでした(手元の marketplace の写しにこのプラグインの記録が無いか、acm の読めない取得元です)",
            "The CLI also connects to where the marketplace and the plugin come from, and acm could not read some of those places (the local copy of the marketplace has no entry of this plugin, or its source is one acm does not read)"
        )
    }

    /// Claude Code: what the new version depends on is not known in
    /// advance, nor where it is fetched from.
    pub fn dependencies_unknown() -> Text {
        text!(
            "新しい版に依存のパッケージがあれば、CLI はその取得先(npm や Bun の registry)にも接続します",
            "If the new version has dependencies, the CLI also connects to where they come from (the registry of npm or Bun)"
        )
    }

    // ---- the check after the run --------------------------------------------------

    /// No JSON on the last line of the output.
    pub fn no_answer(prog: &str) -> Text {
        text!(
            "{prog} の答え(JSON)を読めませんでした",
            "Could not read the answer (JSON) of {prog}",
            prog = prog,
        )
    }

    /// An answer acm does not know (`outcome`, `updateOutcome`).
    pub fn unknown_answer(prog: &str) -> Text {
        text!(
            "{prog} が acm の知らない答えを返しました",
            "{prog} gave an answer acm does not know",
            prog = prog,
        )
    }

    /// Claude Code asks for the approval of a command the marketplace
    /// declares (`shownCommand`).
    pub fn refused_command() -> Text {
        text!(
            "marketplace が宣言したコマンドの承認が要るため、acm では更新しません",
            "acm does not update it because the marketplace declares a command that needs your approval"
        )
    }

    /// The CLI says it failed, with its `failureCode`.
    pub fn failed(prog: &str, code: &str) -> Text {
        let code = name(code);
        text!(
            "{prog} が更新に失敗しました(failureCode: {code})",
            "{prog} could not update it (failureCode: {code})",
            prog = prog,
            code = code,
        )
    }

    /// The CLI says it failed, without a code.
    pub fn failed_no_code(prog: &str) -> Text {
        text!(
            "{prog} が更新に失敗しました",
            "{prog} could not update it",
            prog = prog,
        )
    }

    /// The CLI ended with exit code `code`.
    pub fn exit_code(prog: &str, code: i32) -> Text {
        text!(
            "{prog} が終了コード {code} で終わりました",
            "{prog} ended with exit code {code}",
            prog = prog,
            code = code,
        )
    }

    /// The CLI ended without an exit code.
    pub fn exit_none(prog: &str) -> Text {
        text!(
            "{prog} が終了コードなしで終わりました",
            "{prog} ended without an exit code",
            prog = prog,
        )
    }

    /// The CLI said it updated `key`, but `p` does not say `want`.
    pub fn not_recorded(prog: &str, p: &str, key: &str, want: &str) -> Text {
        let (key, want) = (name(key), name(want));
        text!(
            "{prog} は更新したと答えましたが、{p} の「{key}」の版が {want} になっていません",
            "{prog} said it updated it, but the version of “{key}” in {p} is not {want}",
            prog = prog,
            p = p,
            key = key,
            want = want,
        )
    }

    /// The CLI said it updated the plugin without the new version
    /// (`newVersion`): acm cannot check the record.
    pub fn no_new_version(prog: &str) -> Text {
        text!(
            "{prog} は更新したと答えましたが、新しい版(newVersion)を答えませんでした",
            "{prog} said it updated it, but did not say the new version (newVersion)",
            prog = prog,
        )
    }

    /// The CLI said it updated `key`, but its record in `p` is as it was.
    pub fn record_unchanged(prog: &str, p: &str, key: &str) -> Text {
        let key = name(key);
        text!(
            "{prog} は更新したと答えましたが、{p} の「{key}」の記録は前のままです",
            "{prog} said it updated it, but the record of “{key}” in {p} is as it was",
            prog = prog,
            p = p,
            key = key,
        )
    }

    /// Copilot: the plugin's folder held the same files before and after
    /// its "already at latest".
    pub fn contents_same() -> Text {
        text!(
            "プラグインのフォルダーの中身は、実行の前後で同じでした",
            "The plugin’s folder held the same files before and after the run"
        )
    }

    /// Copilot replaced files of the plugin (`list`) and kept its version.
    pub fn contents_replaced(list: &Text) -> Text {
        text!(
            "Copilot の CLI が、版を変えずにプラグインのフォルダーの中身を入れ替えました(変わったファイル: {list})。入れ替わった中身は、次に Copilot を起動したときから使われます",
            "Copilot’s CLI replaced files in the plugin’s folder without changing the version (files that changed: {list}). What it replaced is used the next time Copilot starts",
            list = list,
        )
    }

    /// Copilot said it was at the latest version, and acm could not compare
    /// the plugin's folder before and after the run.
    pub fn contents_unknown() -> Text {
        text!(
            "版が同じでも、Copilot の CLI はプラグインのフォルダーの中身を入れ替えることがありますが、acm は実行の前後の中身を比べられませんでした(ファイルが多すぎるか、読めないファイルがあります)。入れ替わっていれば、次に Copilot を起動したときから使われます",
            "Copilot’s CLI may replace files in the plugin’s folder even when the version stays the same, and acm could not compare them before and after the run (too many files, or files it cannot read). Anything replaced is used the next time Copilot starts"
        )
    }

    /// The new record's `installPath` is not a folder.
    pub fn install_path_missing(prog: &str, p: &str, key: &str) -> Text {
        let key = name(key);
        text!(
            "{prog} は更新したと答えましたが、{p} の「{key}」の installPath のフォルダーがありません",
            "{prog} said it updated it, but the installPath folder of “{key}” in {p} does not exist",
            prog = prog,
            p = p,
            key = key,
        )
    }

    /// Other records of `p` changed too.
    pub fn others_changed(prog: &str, p: &str) -> Text {
        text!(
            "{prog} の実行で、{p} のほかの記録も変わりました",
            "Running {prog} also changed other records in {p}",
            prog = prog,
            p = p,
        )
    }

    /// `enabledPlugins` of `p` changed.
    pub fn enabled_changed(prog: &str, p: &str) -> Text {
        text!(
            "{prog} の実行で、{p} の enabledPlugins が変わりました",
            "Running {prog} changed enabledPlugins in {p}",
            prog = prog,
            p = p,
        )
    }

    /// No `plugin.json` acm can read in the plugin's folder `p` after the
    /// run.
    pub fn manifest_gone(prog: &str, p: &str) -> Text {
        text!(
            "{prog} の実行の後に、{p} の plugin.json を読めません",
            "After running {prog}, acm cannot read the plugin.json in {p}",
            prog = prog,
            p = p,
        )
    }

    /// The plugin's manifest `p` has no version after the run.
    pub fn no_version_after(prog: &str, p: &str) -> Text {
        text!(
            "{prog} の実行の後の {p} に、版がありません",
            "After running {prog}, {p} has no version",
            prog = prog,
            p = p,
        )
    }

    /// The CLI skipped the update, for its own `reason` (not translated).
    pub fn skipped(reason: &str) -> Text {
        let reason = name(reason);
        text!(
            "CLI は更新を見送りました(理由: {reason})",
            "The CLI skipped the update (reason: {reason})",
            reason = reason,
        )
    }

    /// The CLI skipped the update without a reason.
    pub fn skipped_no_reason() -> Text {
        text!("CLI は更新を見送りました", "The CLI skipped the update")
    }

    /// Copilot cleared the copies `list` of plugins from a directory
    /// marketplace (expected, not a failure).
    pub fn cleared_directory(list: &Text) -> Text {
        text!(
            "Copilot の CLI が、directory の marketplace のプラグインの写しを片付けました: {list}",
            "Copilot’s CLI cleared copies of plugins from a directory marketplace: {list}",
            list = list,
        )
    }

    /// Copilot took the entries `list` of such plugins out of
    /// `enabledPlugins` in `p`.
    pub fn cleared_enabled(p: &str, list: &Text) -> Text {
        text!(
            "Copilot の CLI が、{p} の enabledPlugins から directory の marketplace のプラグインの項目を外しました: {list}",
            "Copilot’s CLI took entries of plugins from a directory marketplace out of enabledPlugins in {p}: {list}",
            p = p,
            list = list,
        )
    }

    /// Copies of other plugins (`list`) are gone after the run.
    pub fn copies_gone(list: &Text) -> Text {
        text!(
            "ほかのプラグインの写しが見つからなくなりました: {list}",
            "Copies of other plugins are gone: {list}",
            list = list,
        )
    }

    /// The CLI left files in the folder it started in (`p`).
    pub fn run_dir_left(p: &str) -> Text {
        text!(
            "CLI が {p} にファイルを残しました(acm は消していません)",
            "The CLI left files in {p} (acm did not delete them)",
            p = p,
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
        let t = network::git(Some(&long));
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
