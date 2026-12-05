//! Guarded writes: plans of file changes, their application with a backup,
//! and the restore of a backup.
//!
//! A [`Plan`] lists, for every path it touches, the state found when it was
//! made ([`Snap`]: absent, a file's bytes, or a link and its target) and the
//! state to leave. Applying it:
//!
//! 1. takes the process-wide write lock (one application at a time);
//! 2. reads every path again and stops with [`WriteError::Stale`] when any of
//!    them differs from the plan (`~/.claude.json` changes often);
//! 3. copies the old states to `~/.acm/backups/<id>/` (with `manifest.json`)
//!    and reads the copies back;
//! 4. writes each new state: a temporary file in the same folder, checked
//!    against the plan once more, then renamed over the target. A link is
//!    removed or created as a link: its target is never touched;
//! 5. reads every path back and compares it with the plan. Any difference,
//!    and any error on the way, puts the old states back from memory.
//!
//! Every path is checked first: never a credential file of
//! [`Paths::denied_files`] or a `.env` (the same deny-list as [`SafeFs`],
//! hard links included, because the old state is read through it), never
//! through a link (no folder on the way may be a link, and the path itself
//! may be one only when the change is about that link).
//!
//! Missing folders are made only under `~/.acm`, or strictly under a
//! folder the plan declares ([`Plan::dir_roots`], P5: the skill folder an
//! update rewrites), compared part by part. Those made under a root are
//! taken away again when the write is undone; folders that become empty
//! are left.
//!
//! A plan of commands ([`Plan::commands`]) writes nothing itself: a plugin
//! switch (P4b) or an update by git or an official CLI (P5) runs, and what
//! it left is checked against its [`Expect`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::market::manage::MarketRole;
use crate::model::HarnessId;
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs, normalize};
use crate::scan::util::{Display, iso8601};
use crate::text::{self, BackupAt, Describe, Problem, Sep, Text};
use crate::write::subject::Subject;

/// Largest file acm rewrites or backs up.
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// One application at a time in this process.
static APPLY_LOCK: Mutex<()> = Mutex::new(());

/// What a CLI's refusal for installed plugins gave (kept apart so
/// [`WriteError`] stays small).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginsRefusal {
    /// The names the refusal gave.
    pub plugins: Vec<String>,
    /// The command for the person.
    pub manual: String,
}

/// Why a write (or a plan of one) failed. The screen gets its
/// [`Describe::problem`]; `Display` is the Japanese message (logs, tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// A file on the deny-list (`~` form).
    Denied(String),
    Link(Text),
    /// A path that changed after the plan was made (`~` form).
    Stale(String),
    /// What an external CLI starts changed after the plan was made (the
    /// CLI's name). Its code is `stale` too: a new plan gets through.
    StaleLaunch(String),
    /// A file that cannot be read as what it is (`~` form, why).
    Parse(String, Text),
    Unsupported(Text),
    Io(Text),
    /// The check after writing found this path (`~` form) different.
    Verify(String),
    Backup(Text),
    /// An external CLI did not leave the expected state (or could not run).
    /// Nothing is put back: the CLI may have changed its own state too.
    Cli {
        code: &'static str,
        reason: Text,
        /// What the CLI printed (summarised, home shown as `~`).
        output: Option<String>,
        /// The backup folder (`~` form).
        dir: String,
    },
    /// Copilot did not remove a marketplace because plugins are installed
    /// from it (stage M, `market_has_plugins`): as [`WriteError::Cli`], with
    /// the names its refusal gave and the command for the person (acm does
    /// not add `--force` by itself).
    HasPlugins {
        reason: Text,
        refused: Box<PluginsRefusal>,
        output: Option<String>,
        /// The backup folder (`~` form).
        dir: String,
    },
    /// An external CLI could not be started; nothing was written or run.
    CliStart {
        code: &'static str,
        reason: Text,
    },
    /// acm does not do it, for a reason with a code of its own (P5:
    /// `not_restorable`, `git_dirty`, ...); nothing was written or run.
    /// `paths`: the files the reason is about (P5: the files of an undo
    /// with uncommitted changes, ...), for a list of their own.
    Refused {
        code: &'static str,
        reason: Text,
        paths: Vec<String>,
    },
    /// A write failed and some paths could not be put back.
    RollbackFailed {
        /// The lines of the failure that started it.
        cause: Vec<Text>,
        /// The paths left as they are (`~` form).
        left: Vec<String>,
        /// The backup folder (`~` form).
        dir: String,
    },
}

impl WriteError {
    pub fn code(&self) -> &'static str {
        match self {
            WriteError::Denied(_) => "denied",
            WriteError::Link(_) => "link",
            WriteError::Stale(_) | WriteError::StaleLaunch(_) => "stale",
            WriteError::Parse(..) => "parse",
            WriteError::Unsupported(_) => "unsupported",
            WriteError::Io(_) => "io",
            WriteError::Verify(_) => "verify_failed",
            WriteError::Backup(_) => "backup_failed",
            WriteError::RollbackFailed { .. } => "rollback_failed",
            WriteError::HasPlugins { .. } => crate::model::MarketCode::HasPlugins.as_str(),
            WriteError::Cli { code, .. }
            | WriteError::CliStart { code, .. }
            | WriteError::Refused { code, .. } => code,
        }
    }
}

/// A failure of an external CLI that ran: nothing is put back, and the
/// copies from before are in `dir`.
fn cli_problem(reason: &Text, output: &Option<String>, dir: &str) -> Problem {
    Problem {
        lines: vec![reason.as_sentence()],
        state: Some(crate::text!(
            "acm は元に戻していません。",
            "acm has not undone anything."
        )),
        backup: Some(BackupAt {
            dir: dir.to_string(),
            text: crate::text!(
                "書き換える前の設定は {dir} にあります。",
                "The settings from before the change are in {dir}.",
                dir = dir,
            ),
        }),
        cli_output: output.clone(),
        ..Problem::default()
    }
}

/// "Make the plan again", the state of a stale plan.
fn replan() -> Text {
    crate::text!("計画を作り直してください。", "Check again.")
}

impl Describe for WriteError {
    fn code(&self) -> &'static str {
        WriteError::code(self)
    }

    fn problem(&self) -> Problem {
        match self {
            WriteError::Denied(p) => Problem::line(crate::text!(
                "{p} には書き込みません(認証情報の可能性があるため)。",
                "acm does not write {p} (it may hold credentials).",
                p = p,
            )),
            WriteError::Link(t)
            | WriteError::Unsupported(t)
            | WriteError::Io(t)
            | WriteError::Backup(t) => Problem::line(t.clone()),
            WriteError::Refused { reason, paths, .. } => Problem {
                paths: paths.clone(),
                ..Problem::line(reason.clone())
            },
            WriteError::Stale(p) => Problem {
                lines: vec![crate::text!(
                    "{p} が計画の後に変わりました。",
                    "{p} changed after the plan was made.",
                    p = p,
                )],
                state: Some(replan()),
                ..Problem::default()
            },
            WriteError::StaleLaunch(prog) => Problem {
                lines: vec![crate::text!(
                    "CLI({prog})の起動先が計画の後に変わりました。",
                    "The program the {prog} CLI runs changed after the plan was made.",
                    prog = prog,
                )],
                state: Some(replan()),
                ..Problem::default()
            },
            WriteError::Parse(p, why) => Problem::line(crate::text!(
                "{p} を読めませんでした({why})。",
                "Could not read {p} ({why}).",
                p = p,
                why = why,
            )),
            WriteError::Verify(p) => Problem {
                lines: vec![crate::text!(
                    "書いた後の確認で {p} が計画と違いました。",
                    "After writing, {p} did not match the plan.",
                    p = p,
                )],
                state: Some(crate::text!("元に戻しました。", "acm put everything back.")),
                ..Problem::default()
            },
            WriteError::Cli {
                reason,
                output,
                dir,
                ..
            } => cli_problem(reason, output, dir),
            WriteError::HasPlugins {
                reason,
                refused,
                output,
                dir,
            } => Problem {
                plugins: refused.plugins.clone(),
                manual: Some(refused.manual.clone()),
                ..cli_problem(reason, output, dir)
            },
            WriteError::CliStart { reason, .. } => Problem {
                lines: vec![reason.as_sentence()],
                state: Some(crate::text!("何も実行していません。", "Nothing was run.")),
                ..Problem::default()
            },
            WriteError::RollbackFailed { cause, left, dir } => Problem {
                lines: std::iter::once(crate::text!(
                    "書き込みに失敗しました。",
                    "The write failed."
                ))
                .chain(cause.iter().map(Text::as_sentence))
                .collect(),
                state: Some(crate::text!(
                    "一部のパスを元に戻せませんでした(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。",
                    "acm could not put some paths back (another program had changed them, or acm could not read or write them)."
                )),
                left: left.clone(),
                backup: Some(BackupAt {
                    dir: dir.clone(),
                    text: crate::text!(
                        "書き換える前のファイルは {dir} にあります。",
                        "The files from before the change are in {dir}.",
                        dir = dir,
                    ),
                }),
                ..Problem::default()
            },
        }
    }
}

/// The Japanese message (`Describe::problem`'s, in one piece).
impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.problem().message().ja())
    }
}

impl std::error::Error for WriteError {}

/// Kind of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// File symbolic link.
    File,
    /// Directory symbolic link.
    Dir,
    /// Directory junction.
    Junction,
}

/// State of one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Snap {
    Absent,
    File(Vec<u8>),
    Link { target: PathBuf, kind: LinkKind },
}

impl Snap {
    /// Content digest (`sha256:<hex>`), stable across runs.
    pub fn digest(&self) -> String {
        let mut h = Sha256::new();
        match self {
            Snap::Absent => h.update(b"absent"),
            Snap::File(b) => {
                h.update(b"file\0");
                h.update(b);
            }
            Snap::Link { target, kind } => {
                h.update(format!("link\0{kind:?}\0").as_bytes());
                h.update(normalize(target).as_bytes());
            }
        }
        hex(&h.finalize())
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Snap::File(b) => Some(b),
            _ => None,
        }
    }

    fn same(&self, other: &Snap) -> bool {
        match (self, other) {
            (Snap::Link { target: a, kind: k }, Snap::Link { target: b, kind: l }) => {
                k == l && normalize(a) == normalize(b)
            }
            _ => self == other,
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// How a file is read for checks and for the diff on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Json,
    Toml,
    /// Shown by size only (a moved agent file, ...).
    Raw,
}

/// What a path is to the person reading the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A harness's settings.
    Config,
    /// A file or link that is moved aside, or put back.
    File,
    /// acm's copy of a moved file under `~/.acm/disabled/`.
    Stash,
    /// acm's ledger of what it moved aside.
    Ledger,
}

/// One path of a plan.
#[derive(Debug, Clone)]
pub struct Change {
    pub path: PathBuf,
    pub before: Snap,
    pub after: Snap,
    pub format: Format,
    pub role: Role,
    /// Shown instead of a diff (the ledger, a moved file).
    pub summary: Option<Text>,
    /// Shown next to the file (a restore that loses a later change).
    pub warning: Option<Text>,
}

/// Predicted state of one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub harness: HarnessId,
    pub before: Option<bool>,
    pub after: Option<bool>,
    /// The asset, when the plan touches several (a restore).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<EffectAsset>,
}

/// Which asset an [`Effect`] is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectAsset {
    pub id: String,
    pub kind: crate::model::Kind,
    pub name: String,
}

/// What a command of a plan must leave behind, checked after it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expect {
    /// A plugin switch (P4b): `key` in the settings `file` at `enabled`,
    /// nothing else of that file changed, and the scan agrees.
    Switch {
        file: PathBuf,
        key: Vec<String>,
        enabled: bool,
    },
    /// A plugin update by its official CLI (P5): its record in `installed`
    /// says the new version, `settings` is as it was.
    PluginUpdate {
        harness: HarnessId,
        /// `name@marketplace`
        key: String,
        installed: PathBuf,
        settings: PathBuf,
        /// The installed record when the plan was made
        /// (`crate::update::plugins::record_of`): the CLI is not started
        /// once it changed.
        record: String,
        /// Copilot: the `enabledPlugins` entries of plugins from directory
        /// marketplaces that the confirmation named as entries its CLI may
        /// take out. Only these may go (a caution); any other change of
        /// `enabledPlugins` is unexpected. Empty for Claude Code.
        cleanup: Vec<String>,
    },
    /// `git merge --ff-only` (P5): `HEAD` of `toplevel` moves from `from`
    /// to `to` on `branch`.
    GitFastForward {
        toplevel: PathBuf,
        branch: String,
        from: String,
        to: String,
    },
    /// `git reset --keep` (P5, the undo of a fast-forward): `HEAD` goes
    /// from `from` back to `to` on `branch`.
    GitResetKeep {
        toplevel: PathBuf,
        branch: String,
        from: String,
        to: String,
    },
    /// A marketplace added, removed or listed by its harness's official
    /// CLI (stage M), checked by [`crate::market::manage::verify`].
    Market(Box<crate::market::manage::MarketExpect>),
}

impl Expect {
    pub fn is_switch(&self) -> bool {
        matches!(self, Expect::Switch { .. })
    }

    pub fn is_market(&self) -> bool {
        matches!(self, Expect::Market(_))
    }

    /// What the approval of a plan is bound to besides the command line.
    pub fn digest_material(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut put = |s: &[u8]| {
            out.extend_from_slice(s);
            out.push(0);
        };
        match self {
            Expect::Switch { file, key, enabled } => {
                put(b"switch");
                put(normalize(file).as_bytes());
                for k in key {
                    put(k.as_bytes());
                }
                put(if *enabled { b"on" } else { b"off" });
            }
            Expect::PluginUpdate {
                harness,
                key,
                installed,
                settings,
                record,
                cleanup,
            } => {
                put(b"plugin-update");
                put(harness.as_str().as_bytes());
                put(key.as_bytes());
                put(normalize(installed).as_bytes());
                put(normalize(settings).as_bytes());
                put(record.as_bytes());
                for e in cleanup {
                    put(b"cleanup");
                    put(e.as_bytes());
                }
            }
            Expect::GitFastForward {
                toplevel,
                branch,
                from,
                to,
            }
            | Expect::GitResetKeep {
                toplevel,
                branch,
                from,
                to,
            } => {
                put(if matches!(self, Expect::GitFastForward { .. }) {
                    b"git-ff"
                } else {
                    b"git-reset-keep"
                });
                put(normalize(toplevel).as_bytes());
                put(branch.as_bytes());
                put(from.as_bytes());
                put(to.as_bytes());
            }
            Expect::Market(m) => {
                put(b"market");
                for part in m.digest_parts() {
                    put(&part);
                }
            }
        }
        out
    }
}

/// An external command a plan runs (P4b: plugin switches by the official
/// CLIs; P5: updates by git and the official CLIs). It is started without
/// a shell, each argument as it is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliCommand {
    /// The harness whose CLI it is (none for git).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessId>,
    /// An allow-listed command name (`claude`, `copilot`, `git`).
    pub program: String,
    /// Passed as they are; the screen gets them with the home as `~` and
    /// user folder names hidden ([`crate::write::display::view`]: git's
    /// `core.hooksPath` names a folder under the home).
    pub args: Vec<String>,
    /// The file `program` resolved to when the plan was made, for the
    /// person to see (`~` form, user folder names hidden): the JS entry of
    /// an npm shim, or the executable itself.
    pub resolved: String,
    /// The program that runs `resolved` when that is another one
    /// (`node.exe` for an npm shim), in the same form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// The resolved executable and its leading arguments (the JS entry of
    /// an npm shim). The plan is stale when it resolves differently.
    #[serde(skip)]
    pub launch: Vec<std::ffi::OsString>,
    /// The asset the command is about.
    #[serde(skip)]
    pub asset_id: String,
    /// What the run must leave behind.
    #[serde(skip)]
    pub expect: Expect,
    /// The folder it starts in (acm's own when `None`).
    #[serde(skip)]
    pub cwd: Option<PathBuf>,
    /// [`CliCommand::cwd`] for the person (`~` form).
    #[serde(rename = "cwd", skip_serializing_if = "Option::is_none")]
    pub cwd_shown: Option<String>,
    /// Its own time limit (the default one when `None`).
    #[serde(skip)]
    pub timeout: Option<std::time::Duration>,
}

impl CliCommand {
    /// The parts of a resolved command that a plan is bound to.
    pub fn launch_of(spec: &crate::cli::LaunchSpec) -> Vec<std::ffi::OsString> {
        std::iter::once(spec.program.clone().into_os_string())
            .chain(spec.args.iter().cloned())
            .collect()
    }

    /// A resolved command for the person ([`CliCommand::resolved`] and
    /// [`CliCommand::runner`]): the file run, and the program that runs it
    /// when that is another one (`node.exe` for an npm shim).
    pub fn launch_shown(paths: &Paths, spec: &crate::cli::LaunchSpec) -> (String, Option<String>) {
        let d = Display::new(paths.home());
        let show = |p: &Path| crate::scan::util::mask_user_dirs(&d.path(p));
        match spec.args.first() {
            Some(entry) => (show(Path::new(entry)), Some(show(&spec.program))),
            None => (show(&spec.program), None),
        }
    }
}

/// A harness that the request covered but that is left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub harness: HarnessId,
    pub reason: Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanKind {
    Toggle,
    Restore,
    /// An update (P5). Only in memory and on the screen: a backup records
    /// it as `toggle` ([`PlanKind::manifest_kind`]), its subject says it is
    /// an update.
    Update,
    /// A marketplace's command (stage M). Recorded as `toggle` too; its
    /// subject says what it is.
    Market,
}

impl PlanKind {
    /// The kind written to `manifest.json`: `toggle` for an update and a
    /// marketplace's command, since older versions of acm read the kind
    /// strictly and would drop the backup from their list.
    pub fn manifest_kind(self) -> PlanKind {
        match self {
            PlanKind::Update | PlanKind::Market => PlanKind::Toggle,
            k => k,
        }
    }
}

/// A checked list of changes, waiting for the person's approval.
#[derive(Debug, Clone)]
pub struct Plan {
    pub id: String,
    /// Binds the approval to these exact changes ([`plan_digest`]).
    pub digest: String,
    pub created_at: String,
    pub kind: PlanKind,
    pub title: Text,
    /// What the plan is about, kept in its backup so the title can be
    /// written in any language later ([`Plan::with_subject`]).
    pub subject: Option<Subject>,
    pub asset_id: Option<String>,
    pub enabled: Option<bool>,
    pub changes: Vec<Change>,
    pub effects: Vec<Effect>,
    pub skipped: Vec<Skipped>,
    pub notes: Vec<Text>,
    /// Folder name under `~/.acm/backups/` used when it is applied.
    pub backup_id: String,
    /// External commands to run instead of writing `changes` (whose new
    /// states are then only what the CLI is expected to write).
    pub commands: Vec<CliCommand>,
    /// Folders under which applying it may make the missing folders of a
    /// path (P5: the canonical skill folder of an update). Each must be a
    /// real folder, with no link on the way, and every `Role::File` change
    /// must lie inside one of them. Without any, folders are made only
    /// under `~/.acm`.
    pub dir_roots: Vec<PathBuf>,
    /// Files copied to the backup but never restored from it (P5: what an
    /// official CLI may change besides the plugin).
    pub kept: Vec<PathBuf>,
    /// What an update plan is about (P5).
    pub update: Option<crate::update::UpdatePlanInfo>,
    /// What a marketplace's plan is about (stage M).
    pub market: Option<crate::market::manage::MarketPlanInfo>,
}

/// Digest over the plan id, every command (its name, what it resolved to,
/// its arguments, what it must leave, its folder and its own time limit)
/// and, for every path, its old and new state.
pub fn plan_digest(id: &str, changes: &[Change], commands: &[CliCommand]) -> String {
    plan_digest_with(id, changes, commands, &[], &[])
}

/// [`plan_digest`], with the folders a plan may make folders under and the
/// files it keeps copies of (neither adds anything when empty).
pub fn plan_digest_with(
    id: &str,
    changes: &[Change],
    commands: &[CliCommand],
    dir_roots: &[PathBuf],
    kept: &[PathBuf],
) -> String {
    let mut h = Sha256::new();
    h.update(id.as_bytes());
    for c in commands {
        h.update([1u8]);
        h.update(c.program.as_bytes());
        for l in &c.launch {
            h.update([2u8]);
            h.update(l.as_encoded_bytes());
        }
        for a in &c.args {
            h.update([0u8]);
            h.update(a.as_bytes());
        }
        h.update([3u8]);
        h.update(c.expect.digest_material());
        if let Some(cwd) = &c.cwd {
            h.update([4u8]);
            h.update(normalize(cwd).as_bytes());
        }
        if let Some(t) = c.timeout {
            h.update([7u8]);
            h.update(t.as_millis().to_le_bytes());
        }
    }
    for c in changes {
        h.update([0u8]);
        h.update(normalize(&c.path).as_bytes());
        h.update([0u8]);
        h.update(c.before.digest().as_bytes());
        h.update([0u8]);
        h.update(c.after.digest().as_bytes());
    }
    for r in dir_roots {
        h.update([5u8]);
        h.update(normalize(r).as_bytes());
    }
    for k in kept {
        h.update([6u8]);
        h.update(normalize(k).as_bytes());
    }
    hex(&h.finalize())
}

/// Random-looking id (16 hex digits) from the clock, the process and a counter.
pub fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    h.update(now.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(N.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hex(&h.finalize()[..8])
}

/// `20261115-093000-1f3a9c` (UTC). The first 3 of the last 6 digits are the
/// milliseconds of the second (hex), so that records of one second keep their
/// order when the list is sorted by id; the other 3 are random.
fn backup_id(now: SystemTime) -> String {
    let iso = iso8601(now).unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
    let stamp: String = iso
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect::<String>()
        .replace('T', "-");
    let millis = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_millis())
        .unwrap_or(0);
    format!("{stamp}-{millis:03x}{}", &new_id()[..3])
}

/// `true` for ids made by [`backup_id`] (safe as a folder name).
pub fn is_backup_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 22
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'-'
        && b[16..]
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

impl Plan {
    /// Builds a plan; the digest and the backup folder are fixed here.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: PlanKind,
        title: Text,
        asset_id: Option<String>,
        enabled: Option<bool>,
        changes: Vec<Change>,
        effects: Vec<Effect>,
        skipped: Vec<Skipped>,
        notes: Vec<Text>,
    ) -> Self {
        let id = new_id();
        let now = SystemTime::now();
        Plan {
            digest: plan_digest(&id, &changes, &[]),
            id,
            created_at: iso8601(now).unwrap_or_default(),
            kind,
            title,
            subject: None,
            asset_id,
            enabled,
            changes,
            effects,
            skipped,
            notes,
            backup_id: backup_id(now),
            commands: Vec::new(),
            dir_roots: Vec::new(),
            kept: Vec::new(),
            update: None,
            market: None,
        }
    }

    /// The digest of the plan as it is now.
    fn rehash(mut self) -> Self {
        self.digest = plan_digest_with(
            &self.id,
            &self.changes,
            &self.commands,
            &self.dir_roots,
            &self.kept,
        );
        self
    }

    /// Adds the external commands the plan runs (the digest covers them).
    pub fn with_commands(mut self, commands: Vec<CliCommand>) -> Self {
        self.commands = commands;
        self.rehash()
    }

    /// Declares the folders under which applying it may make folders (the
    /// digest covers them).
    pub fn with_dir_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.dir_roots = roots;
        self.rehash()
    }

    /// Adds files copied to the backup only (the digest covers them).
    pub fn with_kept(mut self, kept: Vec<PathBuf>) -> Self {
        self.kept = kept;
        self.rehash()
    }

    /// Says what the update plan is about.
    pub fn with_update(mut self, update: crate::update::UpdatePlanInfo) -> Self {
        self.update = Some(update);
        self
    }

    /// Says what the marketplace's plan is about.
    pub fn with_market(mut self, market: crate::market::manage::MarketPlanInfo) -> Self {
        self.market = Some(market);
        self
    }

    /// The bytes the plan holds (old and new states of its files), to cap
    /// what plans waiting for approval keep in memory.
    pub fn held_bytes(&self) -> usize {
        self.changes
            .iter()
            .map(|c| {
                c.before.bytes().map_or(0, <[u8]>::len) + c.after.bytes().map_or(0, <[u8]>::len)
            })
            .sum()
    }

    /// Says what the plan is about; the title becomes the subject's.
    pub fn with_subject(mut self, subject: Subject) -> Self {
        self.title = subject.title();
        self.subject = Some(subject);
        self
    }
}

// ---- checks and states ---------------------------------------------------------

fn shown(paths: &Paths, p: &Path) -> String {
    Display::new(paths.home()).path(p)
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// Refuses denied paths and paths reached through a link. `link_ok`: the
/// path itself may be a link (the change is about the link).
pub fn check_path(
    paths: &Paths,
    fs: &SafeFs,
    path: &Path,
    link_ok: bool,
) -> Result<(), WriteError> {
    if fs.is_denied(path)
        || paths
            .denied_files()
            .iter()
            .any(|d| normalize(d) == normalize(path))
    {
        return Err(WriteError::Denied(shown(paths, path)));
    }
    if !path.is_absolute() {
        return Err(WriteError::Unsupported(crate::text!(
            "{p} は絶対パスではありません",
            "{p} is not an absolute path",
            p = shown(paths, path),
        )));
    }
    for a in path.ancestors().skip(1) {
        if a.parent().is_none() {
            break;
        }
        if is_link(a) {
            return Err(WriteError::Link(crate::text!(
                "{p} はリンクの先にあるため書き込みません(リンク: {link})",
                "acm does not write {p} because it is behind a link (the link: {link})",
                p = shown(paths, path),
                link = shown(paths, a),
            )));
        }
    }
    if !link_ok && is_link(path) {
        return Err(WriteError::Link(crate::text!(
            "{p} はリンクのため書き込みません(リンク先を書き換えることになるため)",
            "acm does not write {p} because it is a link (writing it would change what it points to)",
            p = shown(paths, path),
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn link_kind(p: &Path, ft: std::fs::FileType) -> LinkKind {
    use std::os::windows::fs::FileTypeExt;
    if junction::exists(p).unwrap_or(false) {
        LinkKind::Junction
    } else if ft.is_symlink_dir() {
        LinkKind::Dir
    } else {
        LinkKind::File
    }
}

#[cfg(not(windows))]
fn link_kind(p: &Path, _ft: std::fs::FileType) -> LinkKind {
    if p.is_dir() {
        LinkKind::Dir
    } else {
        LinkKind::File
    }
}

/// Current state of `path`. Files are read through [`SafeFs`].
pub fn snap_of(paths: &Paths, fs: &SafeFs, path: &Path) -> Result<Snap, WriteError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Snap::Absent),
        Err(_) => {
            return Err(WriteError::Io(crate::text!(
                "{p} を確かめられませんでした",
                "Could not check {p}",
                p = shown(paths, path),
            )));
        }
    };
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = std::fs::read_link(path).map_err(|_| {
            WriteError::Io(crate::text!(
                "{p} のリンク先を読めませんでした",
                "Could not read the target of the link {p}",
                p = shown(paths, path),
            ))
        })?;
        return Ok(Snap::Link {
            target,
            kind: link_kind(path, ft),
        });
    }
    if ft.is_dir() {
        return Err(WriteError::Unsupported(is_folder(&shown(paths, path))));
    }
    match fs.read_all(path, MAX_FILE_BYTES) {
        Ok(b) => Ok(Snap::File(b)),
        Err(ReadError::NotFound) => Ok(Snap::Absent),
        Err(ReadError::Denied) => Err(WriteError::Denied(shown(paths, path))),
        Err(ReadError::TooLarge) => Err(WriteError::Unsupported(crate::text!(
            "{p} が大きすぎます",
            "{p} is too large",
            p = shown(paths, path),
        ))),
        Err(ReadError::Io(_)) => Err(WriteError::Io(text::common::read_failed(&shown(
            paths, path,
        )))),
    }
}

/// `p` (`~` form) is a folder where a file or a link was expected.
fn is_folder(p: &str) -> Text {
    crate::text!("{p} はフォルダーです", "{p} is a folder", p = p)
}

/// Stops when `path` is no longer in the state the plan was made from.
fn ensure_unchanged(paths: &Paths, fs: &SafeFs, c: &Change) -> Result<(), WriteError> {
    let now = snap_of(paths, fs, &c.path)?;
    if now.same(&c.before) {
        Ok(())
    } else {
        Err(WriteError::Stale(shown(paths, &c.path)))
    }
}

/// What [`io`] could not do to a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IoOp {
    Write,
    Create,
    Delete,
    CreateLink,
    Replace,
    Record,
    Backup,
}

/// An I/O failure on `p`, one complete sentence per operation.
fn io(paths: &Paths, p: &Path, op: IoOp) -> WriteError {
    let p = shown(paths, p);
    WriteError::Io(match op {
        IoOp::Write => crate::text!(
            "{p} を書き込みできませんでした",
            "Could not write {p}",
            p = p
        ),
        IoOp::Create => crate::text!("{p} を作成できませんでした", "Could not create {p}", p = p),
        IoOp::Delete => crate::text!("{p} を削除できませんでした", "Could not delete {p}", p = p),
        IoOp::CreateLink => crate::text!(
            "{p} をリンクとして作成できませんでした",
            "Could not create {p} as a link",
            p = p,
        ),
        IoOp::Replace => crate::text!(
            "{p} を置き換えできませんでした",
            "Could not replace {p}",
            p = p
        ),
        IoOp::Record => crate::text!("{p} を記録できませんでした", "Could not record {p}", p = p),
        IoOp::Backup => crate::text!(
            "{p} をバックアップできませんでした",
            "Could not back up {p}",
            p = p,
        ),
    })
}

/// Where an application may make folders, and the folders it made under
/// the plan's roots (to take them away again when it is undone).
struct Dirs<'a> {
    roots: &'a [PathBuf],
    made: Vec<PathBuf>,
}

impl<'a> Dirs<'a> {
    fn new(roots: &'a [PathBuf]) -> Self {
        Dirs {
            roots,
            made: Vec::new(),
        }
    }

    /// Removes the folders it made, newest first, when they are empty
    /// again (a failed write leaves nothing new behind). A folder that is
    /// not empty is left.
    fn take_back(&mut self) {
        for d in self.made.drain(..).rev() {
            if is_link(&d) {
                continue;
            }
            let _ = std::fs::remove_dir(&d);
        }
    }
}

/// `The folder of {p} does not exist`.
fn no_folder(paths: &Paths, path: &Path) -> WriteError {
    WriteError::Unsupported(crate::text!(
        "{p} のフォルダーがありません",
        "The folder of {p} does not exist",
        p = shown(paths, path),
    ))
}

/// Makes the folder of `path` when it is missing and lies under `~/.acm`
/// or strictly under one of the plan's roots (part by part, never by
/// comparing strings); elsewhere the folder must already exist. Under a
/// root, each folder is made on its own and recorded.
fn ensure_parent(paths: &Paths, path: &Path, dirs: &mut Dirs) -> Result<(), WriteError> {
    use crate::update::names;
    let Some(parent) = path.parent() else {
        return Err(io(paths, path, IoOp::Write));
    };
    if parent.is_dir() {
        return Ok(());
    }
    if names::contains(&paths.state_dir(), parent) {
        return std::fs::create_dir_all(parent).map_err(|_| io(paths, parent, IoOp::Create));
    }
    let Some(root) = dirs.roots.iter().find(|r| names::inside(r, parent)) else {
        return Err(no_folder(paths, path));
    };
    // From the deepest missing folder up to the first one that exists,
    // which must be the root or lie under it.
    let mut missing: Vec<&Path> = Vec::new();
    let mut at = parent;
    loop {
        if std::fs::symlink_metadata(at).is_ok() {
            if is_link(at) || !at.is_dir() || !names::contains(root, at) {
                return Err(no_folder(paths, path));
            }
            break;
        }
        if !names::inside(root, at) {
            return Err(no_folder(paths, path));
        }
        missing.push(at);
        at = at.parent().ok_or_else(|| no_folder(paths, path))?;
    }
    for d in missing.into_iter().rev() {
        std::fs::create_dir(d).map_err(|_| io(paths, d, IoOp::Create))?;
        dirs.made.push(d.to_path_buf());
    }
    Ok(())
}

/// The roots of a plan: real folders, no link on the way, never a denied
/// path; every `Role::File` change lies strictly inside one of them.
fn check_roots(paths: &Paths, fs: &SafeFs, plan: &Plan) -> Result<(), WriteError> {
    use crate::update::names;
    if plan.dir_roots.is_empty() {
        return Ok(());
    }
    for r in &plan.dir_roots {
        check_path(paths, fs, r, false)?;
        if !r.is_dir() {
            return Err(WriteError::Unsupported(crate::text!(
                "{p} はフォルダーではありません",
                "{p} is not a folder",
                p = shown(paths, r),
            )));
        }
    }
    for c in plan.changes.iter().filter(|c| c.role == Role::File) {
        if !plan.dir_roots.iter().any(|r| names::inside(r, &c.path)) {
            return Err(WriteError::Unsupported(crate::text!(
                "{p} は書き換えるフォルダーの外にあるため、書き込みません",
                "acm does not write {p} because it is outside the folder it rewrites",
                p = shown(paths, &c.path),
            )));
        }
    }
    Ok(())
}

/// Removes whatever is at `path`: a file, or a link (the link only).
fn remove_existing(paths: &Paths, path: &Path) -> Result<(), WriteError> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    let ft = meta.file_type();
    let r = if ft.is_symlink() {
        match link_kind(path, ft) {
            LinkKind::File => std::fs::remove_file(path),
            // Removes the link, never the folder it points to.
            LinkKind::Dir | LinkKind::Junction => std::fs::remove_dir(path),
        }
    } else if ft.is_dir() {
        return Err(WriteError::Unsupported(is_folder(&shown(paths, path))));
    } else {
        std::fs::remove_file(path)
    };
    r.map_err(|_| io(paths, path, IoOp::Delete))
}

fn create_link(
    paths: &Paths,
    path: &Path,
    target: &Path,
    kind: LinkKind,
) -> Result<(), WriteError> {
    #[cfg(windows)]
    let r = match kind {
        LinkKind::File => std::os::windows::fs::symlink_file(target, path),
        LinkKind::Dir => std::os::windows::fs::symlink_dir(target, path),
        LinkKind::Junction => junction::create(target, path),
    };
    #[cfg(not(windows))]
    let r = {
        let _ = kind;
        std::os::unix::fs::symlink(target, path)
    };
    r.map_err(|_| io(paths, path, IoOp::CreateLink))
}

/// `true` when this process can create file symbolic links (Windows needs
/// Developer Mode or administrator rights). Tried in `~/.acm`.
pub fn can_create_file_links(paths: &Paths) -> bool {
    let dir = paths.state_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let target = dir.join(format!(".link-probe-{}", new_id()));
    let link = dir.join(format!(".link-probe-{}", new_id()));
    if std::fs::write(&target, b"").is_err() {
        return false;
    }
    #[cfg(windows)]
    let ok = std::os::windows::fs::symlink_file(&target, &link).is_ok();
    #[cfg(not(windows))]
    let ok = std::os::unix::fs::symlink(&target, &link).is_ok();
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_file(&target);
    ok
}

/// How far a failed [`put`] got with the path itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Touched {
    /// Nothing was done to the path (it may belong to someone else now).
    No,
    /// What was at the path was removed, and nothing new is there.
    Removed,
}

#[derive(Debug)]
struct PutError {
    err: WriteError,
    touched: Touched,
}

fn untouched(err: WriteError) -> PutError {
    PutError {
        err,
        touched: Touched::No,
    }
}

/// Stops when `path` is no longer in state `from` (nothing touched yet).
fn last_look(
    paths: &Paths,
    fs: &SafeFs,
    path: &Path,
    from: Option<&Snap>,
    to: &Snap,
) -> Result<(), PutError> {
    let Some(from) = from else {
        return Ok(());
    };
    ensure_unchanged(
        paths,
        fs,
        &Change {
            path: path.to_path_buf(),
            before: from.clone(),
            after: to.clone(),
            format: Format::Raw,
            role: Role::Config,
            summary: None,
            warning: None,
        },
    )
    .map_err(untouched)
}

/// Leaves `path` in state `to`. `from` is the state it must still be in.
/// On failure, says whether the path itself was touched.
fn put(
    paths: &Paths,
    fs: &SafeFs,
    path: &Path,
    from: Option<&Snap>,
    to: &Snap,
    hooks: &Hooks,
    dirs: &mut Dirs,
) -> Result<(), PutError> {
    let failed = || hooks.fail_put.as_ref().is_some_and(|f| f(path));
    match to {
        Snap::File(bytes) => {
            ensure_parent(paths, path, dirs).map_err(untouched)?;
            // Like `fsutil::write_atomic`, with one more look before the swap.
            let tmp = crate::fsutil::temp_path(path);
            let written = (|| {
                use std::io::Write;
                let mut f = std::fs::File::create_new(&tmp)?;
                f.write_all(bytes)?;
                f.sync_all()
            })();
            if written.is_err() {
                let _ = std::fs::remove_file(&tmp);
                return Err(untouched(io(paths, path, IoOp::Write)));
            }
            // The last look before the swap.
            if let Some(from) = from
                && let Err(e) = ensure_unchanged(
                    paths,
                    fs,
                    &Change {
                        path: path.to_path_buf(),
                        before: from.clone(),
                        after: to.clone(),
                        format: Format::Raw,
                        role: Role::Config,
                        summary: None,
                        warning: None,
                    },
                )
            {
                let _ = std::fs::remove_file(&tmp);
                return Err(untouched(e));
            }
            // A link at the path is replaced as a link (never written through).
            let mut touched = Touched::No;
            if is_link(path) {
                if let Err(e) = remove_existing(paths, path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(untouched(e));
                }
                touched = Touched::Removed;
            }
            if failed() {
                let _ = std::fs::remove_file(&tmp);
                return Err(PutError {
                    err: io(paths, path, IoOp::Replace),
                    touched,
                });
            }
            std::fs::rename(&tmp, path).map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                PutError {
                    err: io(paths, path, IoOp::Replace),
                    touched,
                }
            })
        }
        Snap::Absent => {
            // The last look before removing.
            last_look(paths, fs, path, from, to)?;
            remove_existing(paths, path).map_err(untouched)
        }
        Snap::Link { target, kind } => {
            ensure_parent(paths, path, dirs).map_err(untouched)?;
            // The last look before replacing it with a link.
            last_look(paths, fs, path, from, to)?;
            remove_existing(paths, path).map_err(untouched)?;
            let removed = |err| PutError {
                err,
                touched: Touched::Removed,
            };
            if failed() {
                return Err(removed(io(paths, path, IoOp::CreateLink)));
            }
            create_link(paths, path, target, *kind).map_err(removed)
        }
    }
}

// ---- backups -------------------------------------------------------------------

/// One path of a backup.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub path: PathBuf,
    pub role: Role,
    /// `absent`, `file` or `link`.
    pub before: String,
    /// File name of the copy in the backup folder (`file`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_target: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_kind: Option<LinkKind>,
    pub before_digest: String,
    /// State acm left (to warn when the file changed afterwards).
    pub after_digest: String,
}

/// `~/.acm/backups/<id>/manifest.json`
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub created_at: String,
    pub kind: PlanKind,
    /// The plan's title in Japanese. Always written: older versions of acm
    /// need it (a manifest without it is left out of their list).
    pub title: String,
    /// What the plan was about ([`Plan::subject`]); the title on the
    /// screen is made from it ([`backup_title`]). Read leniently: a subject
    /// this version does not know is `None`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::write::subject::lenient"
    )]
    pub subject: Option<Subject>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    /// `pending` while writing, then `applied` or `rolledBack`.
    pub status: String,
    pub entries: Vec<BackupEntry>,
    /// The external commands that wrote the files (`claude`, `copilot`),
    /// when it was a plugin switch by the official CLIs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    /// Files copied for the record only ([`Plan::kept`]): never restored.
    /// Older versions of acm do not read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<KeptEntry>,
}

/// A file copied for the record only (`k<i>.bin`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptEntry {
    pub path: PathBuf,
    /// The copy's file name; none when the file was absent or a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    /// [`Snap::digest`] of what was there.
    pub digest: String,
}

/// The kind of a backup as the screen shows it: `update` when its subject
/// is an update, `market` when it is a marketplace's command (its manifest
/// says `toggle`, see [`PlanKind::manifest_kind`]).
pub fn backup_kind(m: &Manifest) -> PlanKind {
    match &m.subject {
        Some(Subject::Update(_)) => PlanKind::Update,
        Some(Subject::Market(_)) => PlanKind::Market,
        _ => m.kind,
    }
}

/// Copies `bytes` to `<dir>/<name>` and reads the copy back.
fn copy_blob(
    paths: &Paths,
    dir: &Path,
    name: &str,
    of: &Path,
    bytes: &[u8],
) -> Result<(), WriteError> {
    let blob = dir.join(name);
    std::fs::write(&blob, bytes).map_err(|_| io(paths, &blob, IoOp::Backup))?;
    // Read the copy back: a backup that is not there is no backup.
    let back = std::fs::read(&blob).map_err(|_| io(paths, &blob, IoOp::Backup))?;
    if back != bytes {
        return Err(WriteError::Backup(crate::text!(
            "{p} のバックアップが元と一致しません",
            "The backup of {p} does not match the original",
            p = shown(paths, of),
        )));
    }
    Ok(())
}

/// Writes `manifest.json` whole or not at all ([`crate::fsutil::write_atomic`]):
/// a manifest cut short would drop its backup from the list.
fn write_manifest(paths: &Paths, dir: &Path, m: &Manifest) -> Result<(), WriteError> {
    let text = serde_json::to_vec_pretty(m).map_err(|_| io(paths, dir, IoOp::Record))?;
    crate::fsutil::write_atomic(&dir.join("manifest.json"), &text)
        .map_err(|_| io(paths, dir, IoOp::Record))
}

/// Copies the old state of every path of `plan` to its backup folder and
/// writes the manifest: the subject, and the title in Japanese for older
/// versions of acm.
fn backup(paths: &Paths, plan: &Plan) -> Result<(PathBuf, Manifest), WriteError> {
    let dir = paths.backups_dir().join(&plan.backup_id);
    if dir.exists() {
        return Err(WriteError::Backup(crate::text!(
            "バックアップの置き場所がすでにあります。計画を作り直してください",
            "The backup folder of this plan already exists. Check again"
        )));
    }
    std::fs::create_dir_all(&dir).map_err(|_| io(paths, &dir, IoOp::Create))?;
    let mut entries = Vec::new();
    for (i, c) in plan.changes.iter().enumerate() {
        let mut e = BackupEntry {
            path: c.path.clone(),
            role: c.role,
            before: "absent".into(),
            blob: None,
            link_target: None,
            link_kind: None,
            before_digest: c.before.digest(),
            after_digest: c.after.digest(),
        };
        match &c.before {
            Snap::Absent => {}
            Snap::File(bytes) => {
                let name = format!("{i}.bin");
                copy_blob(paths, &dir, &name, &c.path, bytes)?;
                e.before = "file".into();
                e.blob = Some(name);
            }
            Snap::Link { target, kind } => {
                e.before = "link".into();
                e.link_target = Some(target.clone());
                e.link_kind = Some(*kind);
            }
        }
        entries.push(e);
    }
    let fs = SafeFs::new(paths);
    let mut kept = Vec::new();
    for (i, p) in plan.kept.iter().enumerate() {
        let snap = snap_of(paths, &fs, p)?;
        let mut e = KeptEntry {
            path: p.clone(),
            blob: None,
            digest: snap.digest(),
        };
        if let Snap::File(bytes) = &snap {
            let name = format!("k{i}.bin");
            copy_blob(paths, &dir, &name, p, bytes)?;
            e.blob = Some(name);
        }
        kept.push(e);
    }
    let m = Manifest {
        version: 1,
        id: plan.backup_id.clone(),
        created_at: plan.created_at.clone(),
        kind: plan.kind.manifest_kind(),
        title: plan.title.ja().to_owned(),
        subject: plan.subject.clone(),
        asset_id: plan.asset_id.clone(),
        status: "pending".into(),
        entries,
        commands: plan.commands.iter().map(|c| c.program.clone()).collect(),
        kept,
    };
    write_manifest(paths, &dir, &m)?;
    Ok((dir, m))
}

/// The backups, newest first. Unreadable folders are skipped.
pub fn list_backups(paths: &Paths) -> Vec<Manifest> {
    let Ok(rd) = std::fs::read_dir(paths.backups_dir()) else {
        return Vec::new();
    };
    let mut out: Vec<Manifest> = rd
        .filter_map(Result::ok)
        .filter(|e| is_backup_id(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let text = std::fs::read(e.path().join("manifest.json")).ok()?;
            serde_json::from_slice::<Manifest>(&text).ok()
        })
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

/// The title of a backup as the screen shows it, in both languages: made
/// from its subject, else from its stored title when that has a shape acm
/// wrote, else the stored title as it is ([`crate::write::subject::title_for`]).
pub fn backup_title(m: &Manifest) -> Text {
    crate::write::subject::title_for(m.subject.as_ref(), &m.title)
}

/// One backup by id.
pub fn read_backup(paths: &Paths, id: &str) -> Option<Manifest> {
    if !is_backup_id(id) {
        return None;
    }
    let text = std::fs::read(paths.backups_dir().join(id).join("manifest.json")).ok()?;
    serde_json::from_slice(&text).ok()
}

/// A manifest entry that does not make sense.
pub(crate) fn broken_record() -> WriteError {
    WriteError::Backup(crate::text!(
        "バックアップの記録が壊れています",
        "The record of the backup is broken"
    ))
}

/// The state the entry `e` of backup `id` records from before the write
/// (a file's copy is read and checked against its digest).
pub(crate) fn backup_state(paths: &Paths, id: &str, e: &BackupEntry) -> Result<Snap, WriteError> {
    match e.before.as_str() {
        "absent" => Ok(Snap::Absent),
        "file" => {
            let name = e.blob.as_deref().unwrap_or_default();
            if !name.ends_with(".bin") || name.contains(['/', '\\', ':']) || name.contains("..") {
                return Err(broken_record());
            }
            let blob = paths.backups_dir().join(id).join(name);
            let bytes = std::fs::read(&blob).map_err(|_| {
                WriteError::Backup(crate::text!(
                    "バックアップのファイルが見つかりません",
                    "A file of the backup was not found"
                ))
            })?;
            let snap = Snap::File(bytes);
            if snap.digest() != e.before_digest {
                return Err(WriteError::Backup(crate::text!(
                    "バックアップのファイルが記録と一致しません",
                    "A file of the backup does not match its record"
                )));
            }
            Ok(snap)
        }
        "link" => match (&e.link_target, e.link_kind) {
            (Some(t), Some(k)) => Ok(Snap::Link {
                target: t.clone(),
                kind: k,
            }),
            _ => Err(broken_record()),
        },
        _ => Err(broken_record()),
    }
}

/// Format of a path for checks and diffs.
pub fn format_of(path: &Path) -> Format {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".json") || name.ends_with(".jsonc") {
        Format::Json
    } else if name.ends_with(".toml") {
        Format::Toml
    } else {
        Format::Raw
    }
}

/// Plan that puts every path of backup `id` back to its state before that
/// write. Paths that changed since acm wrote them carry a warning. The
/// backup of an update, or of a restore of one, is restored the way its
/// method needs ([`crate::update::restore::plan`]).
pub fn plan_restore(paths: &Paths, id: &str) -> Result<Plan, WriteError> {
    plan_restore_holding(paths, id, &|| {})
}

/// [`plan_restore`], calling `before_holding` once, right before the plan
/// keeps its first change (not at all when there is nothing to restore or
/// it fails before): the server lets older plans of updates go there when
/// the backup is an update's.
pub fn plan_restore_holding(
    paths: &Paths,
    id: &str,
    before_holding: &dyn Fn(),
) -> Result<Plan, WriteError> {
    let m = read_backup(paths, id)
        .ok_or_else(|| WriteError::Backup(text::common::backup_not_found()))?;
    // A marketplace's command is not restored by acm (stage M).
    if let Some(Subject::Market(s)) = &m.subject {
        return Err(WriteError::Refused {
            code: crate::model::UpdateCode::NotRestorable.as_str(),
            reason: crate::market::manage::words::not_restorable(s.action),
            paths: Vec::new(),
        });
    }
    if crate::update::restore::update_subject(&m).is_some() {
        return crate::update::restore::plan_holding(paths, id, &m, before_holding);
    }
    restore_entries_holding(paths, id, &m, before_holding)
}

/// Plan that puts every entry of the backup `m` (whose id is `id`) back
/// whole, as [`plan_restore`] does for a switch.
pub fn restore_entries(paths: &Paths, id: &str, m: &Manifest) -> Result<Plan, WriteError> {
    restore_entries_holding(paths, id, m, &|| {})
}

/// [`restore_entries`], calling `before_holding` right before the first
/// change is kept ([`plan_restore_holding`]).
pub fn restore_entries_holding(
    paths: &Paths,
    id: &str,
    m: &Manifest,
    before_holding: &dyn Fn(),
) -> Result<Plan, WriteError> {
    let fs = SafeFs::new(paths);
    let mut changes = Vec::new();
    for e in &m.entries {
        if let Some(c) = restore_change(paths, &fs, id, e)? {
            if changes.is_empty() {
                before_holding();
            }
            changes.push(c);
        }
    }
    if changes.is_empty() {
        return Err(nothing_to_restore());
    }
    let effects = restore_effects(paths, &changes);
    let mut notes: Vec<Text> = Vec::new();
    if !m.commands.is_empty() {
        let mut programs = m.commands.clone();
        programs.dedup();
        notes.push(restored_without_cli(&programs));
    }
    // The title counts the restores (`×2`) instead of nesting them: the
    // subject of what is put back, else one read from its old title.
    let src = m
        .subject
        .clone()
        .or_else(|| Subject::from_legacy_title(&m.title));
    let subject = Subject::restore_of(id, src.as_ref(), &m.title);
    Ok(Plan::new(
        PlanKind::Restore,
        subject.title(),
        m.asset_id.clone(),
        None,
        changes,
        effects,
        Vec::new(),
        notes,
    )
    .with_subject(subject))
}

/// The change that puts the path of entry `e` (of backup `id`) back as it
/// was before that write, with a warning when it changed since acm wrote
/// it; `None` when it is as it was already.
pub(crate) fn restore_change(
    paths: &Paths,
    fs: &SafeFs,
    id: &str,
    e: &BackupEntry,
) -> Result<Option<Change>, WriteError> {
    let link_ok = e.before == "link" || e.role == Role::File;
    check_path(paths, fs, &e.path, link_ok)?;
    let target = backup_state(paths, id, e)?;
    let now = snap_of(paths, fs, &e.path)?;
    if now.same(&target) {
        return Ok(None);
    }
    let warning = (now.digest() != e.after_digest).then(|| {
        crate::text!(
            "acm が書いた後にも変わっています。戻すと、その後の変更も消えます",
            "It has changed since acm wrote it. Restoring it also undoes those later changes"
        )
    });
    Ok(Some(Change {
        path: e.path.clone(),
        before: now,
        after: target,
        format: format_of(&e.path),
        role: e.role,
        summary: None,
        warning,
    }))
}

/// Everything is as it was at the backup.
pub(crate) fn nothing_to_restore() -> WriteError {
    WriteError::Unsupported(crate::text!(
        "このバックアップの時点と同じ状態のため、戻すものがありません",
        "Everything is as it was at this backup, so there is nothing to restore"
    ))
}

/// The note of a restore of a switch made by the official CLIs `programs`.
fn restored_without_cli(programs: &[String]) -> Text {
    let many = programs.len() > 1;
    let programs = text::list(programs, Sep::Dot);
    if many {
        crate::text!(
            "この記録は公式の CLI({programs})で切り替えたときのものです。戻すときは CLI を使わず、設定ファイルを直接書き戻します。CLI が自分で持っている記録と食い違うことがあります",
            "This backup is from a switch made by the official CLIs ({programs}). The restore does not use them: it writes the settings files back directly, so the CLIs’ own records may disagree",
            programs = programs,
        )
    } else {
        crate::text!(
            "この記録は公式の CLI({programs})で切り替えたときのものです。戻すときは CLI を使わず、設定ファイルを直接書き戻します。CLI が自分で持っている記録と食い違うことがあります",
            "This backup is from a switch made by the official CLI ({programs}). The restore does not use it: it writes the settings files back directly, so the CLI’s own records may disagree",
            programs = programs,
        )
    }
}

/// What a restore switches: the scan of now against the scan with the
/// restored settings files (and ledger), per asset and harness. A moved
/// item that the ledger no longer lists goes back to its place (on).
pub(crate) fn restore_effects(paths: &Paths, changes: &[Change]) -> Vec<Effect> {
    use std::collections::BTreeMap;
    let overlay: crate::scan::Overlay = changes
        .iter()
        .filter_map(|c| match &c.after {
            Snap::File(b) => Some((normalize(&c.path), Some(b.clone()))),
            Snap::Absent => Some((normalize(&c.path), None)),
            Snap::Link { .. } => None,
        })
        .collect();
    let now = crate::scan::scan(paths);
    let then = crate::scan::scan_overlaid(paths, &overlay);
    let states = |r: &crate::model::AssetsResponse| {
        let mut m: BTreeMap<(String, HarnessId), (Option<bool>, EffectAsset, bool)> =
            BTreeMap::new();
        for a in &r.assets {
            for rd in &a.readers {
                m.insert(
                    (a.id.clone(), rd.harness),
                    (
                        rd.enabled,
                        EffectAsset {
                            id: a.id.clone(),
                            kind: a.kind,
                            name: a.name.clone(),
                        },
                        a.stashed,
                    ),
                );
            }
        }
        m
    };
    let (before, after) = (states(&now), states(&then));
    let mut out = Vec::new();
    for (key, (was, asset, stashed)) in &before {
        let will = match after.get(key) {
            Some((s, _, _)) => *s,
            // Taken out of the ledger: back in its place.
            None if *stashed => Some(true),
            None => continue,
        };
        if will != *was {
            out.push(Effect {
                harness: key.1,
                before: *was,
                after: will,
                asset: Some(asset.clone()),
            });
        }
    }
    for (key, (will, asset, _)) in &after {
        if !before.contains_key(key) {
            out.push(Effect {
                harness: key.1,
                before: None,
                after: *will,
                asset: Some(asset.clone()),
            });
        }
    }
    out
}

// ---- apply ---------------------------------------------------------------------

/// Called with each path right after it is written ([`Hooks`]).
pub type AfterWrite = Box<dyn Fn(&Path) + Send + Sync>;

/// Runs when a failed write starts to put things back ([`Hooks`]).
pub type OnRollback = Box<dyn Fn() + Send + Sync>;

/// Answers "make this write fail" for a path ([`Hooks`]).
pub type FailPut = Box<dyn Fn(&Path) -> bool + Send + Sync>;

/// Test seams: a disk or another program changing a file between the
/// checks, and writes that fail half way.
#[doc(hidden)]
#[derive(Default)]
pub struct Hooks {
    /// Runs after each path is written (before the final check).
    pub after_write: Option<AfterWrite>,
    /// Runs before each path is written (after the first re-read).
    pub before_put: Option<AfterWrite>,
    /// `true` makes the last step of writing that path fail (the rename of
    /// a file, the creation of a link), including when it is put back.
    pub fail_put: Option<FailPut>,
    /// Runs once when a failed write starts to put the old states back.
    pub before_rollback: Option<OnRollback>,
    /// Runs while putting a path back, after it was read again and before
    /// it is written.
    pub before_restore: Option<AfterWrite>,
    /// Time limit of external commands that have none of their own
    /// ([`CliCommand::timeout`] comes first; the default is long).
    pub cli_timeout: Option<std::time::Duration>,
}

/// How an application ended (`ApplyResult.outcome`): an update's (P5), or
/// a marketplace's command's (stage M). An update's has the shape it had
/// in P5 (`kind`, `from`, `to`); the rest is a marketplace's only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub kind: crate::update::OutcomeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The marketplace's name, as the CLI or its files say it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its row's id ([`crate::market::catalogs::row_id`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marketplace_id: Option<String>,
    /// A removal: how to add it again (a source that passed the input
    /// check only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readd: Option<crate::market::manage::Readd>,
}

impl From<crate::update::UpdateOutcome> for Outcome {
    fn from(o: crate::update::UpdateOutcome) -> Self {
        Outcome {
            kind: o.kind,
            from: o.from,
            to: o.to,
            name: None,
            marketplace_id: None,
            readd: None,
        }
    }
}

/// Result of a successful application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub backup_id: String,
    pub backup_dir: PathBuf,
    /// Cautions about the result (P5: what an update's check noticed).
    pub notes: Vec<Text>,
    /// How an update (P5) or a marketplace's command (stage M) ended.
    pub outcome: Option<Outcome>,
}

fn verify(paths: &Paths, fs: &SafeFs, c: &Change) -> Result<(), WriteError> {
    let now = snap_of(paths, fs, &c.path).map_err(|_| WriteError::Verify(shown(paths, &c.path)))?;
    if !now.same(&c.after) {
        return Err(WriteError::Verify(shown(paths, &c.path)));
    }
    // The file must still parse as what it is.
    if let Snap::File(b) = &now {
        let ok = match c.format {
            Format::Json => std::str::from_utf8(b).ok().is_some_and(|t| {
                crate::scan::jsonc::parse(t.trim_start_matches('\u{feff}')).is_ok()
            }),
            Format::Toml => crate::scan::parse_toml(b).is_some(),
            Format::Raw => true,
        };
        if !ok {
            return Err(WriteError::Verify(shown(paths, &c.path)));
        }
    }
    Ok(())
}

/// Applies `plan` (see the module docs). On any failure after the first
/// write, every path is put back to its old state.
pub fn apply(paths: &Paths, plan: &Plan, hooks: &Hooks) -> Result<Applied, WriteError> {
    let _lock = APPLY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !plan.commands.is_empty() {
        return apply_cli(paths, plan, hooks);
    }
    let fs = SafeFs::new(paths);
    check_roots(paths, &fs, plan)?;
    for c in &plan.changes {
        let link_ok = matches!(c.before, Snap::Link { .. }) || matches!(c.after, Snap::Link { .. });
        check_path(paths, &fs, &c.path, link_ok)?;
        ensure_unchanged(paths, &fs, c)?;
    }
    for k in &plan.kept {
        check_path(paths, &fs, k, false)?;
    }
    let (dir, mut manifest) = backup(paths, plan)?;

    // Paths acm changed, and whether "absent" is a state acm left there.
    let mut done: Vec<(&Change, bool)> = Vec::new();
    let mut failure: Option<WriteError> = None;
    let mut dirs = Dirs::new(&plan.dir_roots);
    for c in &plan.changes {
        if let Some(h) = &hooks.before_put {
            h(&c.path);
        }
        match put(
            paths,
            &fs,
            &c.path,
            Some(&c.before),
            &c.after,
            hooks,
            &mut dirs,
        ) {
            Ok(()) => {
                done.push((c, false));
                if let Some(h) = &hooks.after_write {
                    h(&c.path);
                }
            }
            Err(PutError { err, touched }) => {
                // Only a path acm actually touched is put back; one that
                // failed before (it could not be read, or someone else had
                // changed it) is left as it is.
                if touched == Touched::Removed {
                    done.push((c, true));
                }
                failure = Some(err);
                break;
            }
        }
    }
    if failure.is_none() {
        for c in &plan.changes {
            if let Err(e) = verify(paths, &fs, c) {
                failure = Some(e);
                break;
            }
        }
    }
    if let Some(e) = failure {
        // Back to the old states, newest first. A path is written only when
        // it still holds what acm left there (its old state, the new state,
        // or nothing after a removal); anything else belongs to someone
        // else now and is left alone.
        if let Some(h) = &hooks.before_rollback {
            h();
        }
        let mut left: Vec<String> = Vec::new();
        let all: Vec<(&Change, bool)> = if matches!(e, WriteError::Verify(_)) {
            plan.changes.iter().map(|c| (c, false)).collect()
        } else {
            done
        };
        for (c, absent_ok) in all.iter().rev() {
            let now = match snap_of(paths, &fs, &c.path) {
                Ok(now) => now,
                Err(_) => {
                    left.push(shown(paths, &c.path));
                    continue;
                }
            };
            if now.same(&c.before) {
                continue;
            }
            let ours = now.same(&c.after) || (*absent_ok && now == Snap::Absent);
            if ours && let Some(h) = &hooks.before_restore {
                h(&c.path);
            }
            // `now` is checked once more right before the write.
            if !ours || put(paths, &fs, &c.path, Some(&now), &c.before, hooks, &mut dirs).is_err() {
                left.push(shown(paths, &c.path));
            }
        }
        // The folders it made, when they are empty again.
        dirs.take_back();
        let restored = left.is_empty();
        manifest.status = if restored { "rolledBack" } else { "failed" }.into();
        let _ = write_manifest(paths, &dir, &manifest);
        log::warn!(
            "書き込みに失敗しました({}、{})",
            e.code(),
            if restored {
                "元に戻しました"
            } else {
                "元に戻せませんでした"
            }
        );
        return Err(if restored {
            e
        } else {
            // What happened, without what acm did about it (it did not put
            // everything back after all).
            WriteError::RollbackFailed {
                cause: e.problem().lines,
                left,
                dir: shown(paths, &dir),
            }
        });
    }
    manifest.status = "applied".into();
    write_manifest(paths, &dir, &manifest)?;
    log::info!("書き込みを適用しました({} 件のパス)", plan.changes.len());
    Ok(Applied {
        backup_id: plan.backup_id.clone(),
        backup_dir: dir,
        notes: Vec::new(),
        outcome: plan.update.as_ref().map(|u| u.updated().into()),
    })
}

// ---- external CLIs (P4b) ---------------------------------------------------------

/// The CLI's output for the error message: the end of it (its last lines,
/// each on a line of its own, as git lists the files it stopped at), every
/// address masked (no user, password, query or fragment: a credentialed
/// remote in git's or a CLI's message), the home shown as `~`, at most a
/// few hundred characters. Every command's output reaches the screen
/// through here.
pub(crate) fn output_summary(paths: &Paths, out: &str) -> String {
    let out = crate::scan::mcp::mask_urls_in(out);
    let text = home_shown(paths, &out);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(8)..].join("\n");
    let mut short: String = tail
        .chars()
        .rev()
        .take(600)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if short.len() < tail.len() {
        short.insert(0, '…');
    }
    short
}

/// `text` with the home (as written, with `/`, resolved, and with its
/// backslashes escaped as JSON writes them) as `~`, and a user name in any
/// other path (another profile, a temporary folder) hidden: what a
/// command's output or argument shows on the screen.
pub(crate) fn home_shown(paths: &Paths, text: &str) -> String {
    let home = paths.home().to_string_lossy().into_owned();
    let mut text = text
        .replace(&home, "~")
        .replace(&home.replace('\\', "/"), "~");
    if let Ok(c) = std::fs::canonicalize(paths.home()) {
        let c = crate::scan::util::strip_verbatim(&c.to_string_lossy());
        text = text.replace(&c, "~");
    }
    text = text.replace(&home.replace('\\', "\\\\"), "~");
    crate::scan::util::mask_user_dirs(&text)
}

/// A plan that runs commands writes nothing itself ([`apply_cli`]): each
/// of its changes must be the predicted change of a switch's settings
/// file, and the commands of an update or of a marketplace (stage M) come
/// with no changes at all. A plan that also edits other files, or mixes
/// switches, updates and marketplaces' commands, is refused.
pub fn check_mixed(changes: &[Change], commands: &[CliCommand]) -> Result<(), WriteError> {
    if commands.is_empty() {
        return Ok(());
    }
    let mixes_files = || {
        WriteError::Unsupported(crate::text!(
            "CLI の実行とファイルの書き換えが 1 つの計画に混ざっているため、適用しません",
            "acm does not apply this plan because it mixes running a CLI with rewriting files"
        ))
    };
    let mixes_kinds = || {
        WriteError::Unsupported(crate::text!(
            "種類の違うコマンドが 1 つの計画に混ざっているため、適用しません",
            "acm does not apply this plan because it mixes commands of different kinds"
        ))
    };
    let markets = commands.iter().filter(|c| c.expect.is_market()).count();
    if markets > 0 && markets != commands.len() {
        return Err(mixes_kinds());
    }
    let switches = commands.iter().filter(|c| c.expect.is_switch()).count();
    if switches == 0 {
        return if changes.is_empty() {
            Ok(())
        } else {
            Err(mixes_files())
        };
    }
    if switches != commands.len() {
        return Err(mixes_kinds());
    }
    let predicted = |c: &Change| {
        c.role == Role::Config
            && commands.iter().any(|m| match &m.expect {
                Expect::Switch { file, .. } => normalize(file) == normalize(&c.path),
                _ => false,
            })
    };
    if changes.iter().all(predicted) {
        Ok(())
    } else {
        Err(mixes_files())
    }
}

/// `e` with the backup folder and the command's output, when the check
/// after an update's command left them out.
fn with_backup(e: WriteError, dir: &str, summary: &str) -> WriteError {
    match e {
        WriteError::Cli {
            code,
            reason,
            output,
            dir: d,
        } => WriteError::Cli {
            code,
            reason,
            output: output.or_else(|| (!summary.is_empty()).then(|| summary.to_string())),
            dir: if d.is_empty() { dir.to_string() } else { d },
        },
        WriteError::HasPlugins {
            reason,
            refused,
            output,
            dir: d,
        } => WriteError::HasPlugins {
            reason,
            refused,
            output: output.or_else(|| (!summary.is_empty()).then(|| summary.to_string())),
            dir: if d.is_empty() { dir.to_string() } else { d },
        },
        e => e,
    }
}

/// Parses a settings file the way the scan does (plain JSON).
fn settings_value(s: &Snap) -> Option<serde_json::Value> {
    match s {
        Snap::Absent => Some(serde_json::json!({})),
        Snap::File(b) => serde_json::from_slice(b).ok(),
        Snap::Link { .. } => None,
    }
}

fn without(mut v: serde_json::Value, key: &[String]) -> serde_json::Value {
    if let Some((last, parents)) = key.split_last() {
        let mut cur = &mut v;
        for k in parents {
            match cur.get_mut(k) {
                Some(next) => cur = next,
                None => return v,
            }
        }
        if let Some(o) = cur.as_object_mut() {
            o.shift_remove(last);
            if o.is_empty() && !parents.is_empty() {
                // `enabledPlugins` created for this key only.
                let mut cur = &mut v;
                for k in &parents[..parents.len() - 1] {
                    cur = cur.get_mut(k).expect("walked above");
                }
                if let Some(o) = cur.as_object_mut() {
                    o.shift_remove(&parents[parents.len() - 1]);
                }
            }
        }
    }
    v
}

/// What a command of a plan started from, found right before the backup.
enum Start {
    /// A switch (P4b): its settings file is the plan's change.
    Switch,
    /// An update (P5), by [`crate::update::precheck`].
    Update(Box<crate::update::Before>),
    /// A marketplace's command (stage M), by
    /// [`crate::market::manage::precheck`].
    Market(crate::market::manage::MarketBefore),
}

/// Applies a plan of external commands: backs the settings up, runs each
/// command, then checks the result. A switch is checked the way the scan
/// reads it; an update by [`crate::update::verify`], after
/// [`crate::update::precheck`] found its starting state unchanged; a
/// marketplace's command the same way, by [`crate::market::manage`]. A run
/// that does not reach the expected state fails without putting anything
/// back (the command may also have changed state acm does not read); the
/// error says where the backup is.
fn apply_cli(paths: &Paths, plan: &Plan, hooks: &Hooks) -> Result<Applied, WriteError> {
    check_mixed(&plan.changes, &plan.commands)?;
    let fs = SafeFs::new(paths);
    for c in &plan.changes {
        check_path(paths, &fs, &c.path, false)?;
        ensure_unchanged(paths, &fs, c)?;
    }
    for k in &plan.kept {
        check_path(paths, &fs, k, false)?;
    }
    // The command must still be the one the person saw.
    let search = paths.cli_search();
    let mut specs = Vec::new();
    for cmd in &plan.commands {
        let spec =
            crate::cli::resolve_in(&cmd.program, &search).map_err(|e| WriteError::CliStart {
                code: crate::cli::RunError::Resolve(e.clone()).code(),
                reason: e.text(paths),
            })?;
        if CliCommand::launch_of(&spec) != cmd.launch {
            return Err(WriteError::StaleLaunch(cmd.program.clone()));
        }
        specs.push(spec);
    }
    // An update's starting state (nothing is started when it changed). A
    // switch started in `~/.acm/run` needs it to be acm's empty folder, as
    // an update does.
    let run_dir = paths.run_dir();
    let in_run_dir = |cmd: &CliCommand| {
        cmd.cwd
            .as_ref()
            .is_some_and(|c| crate::update::names::same(c, &run_dir))
    };
    let mut befores = Vec::new();
    for cmd in &plan.commands {
        befores.push(match &cmd.expect {
            Expect::Switch { .. } => {
                if in_run_dir(cmd) {
                    crate::update::plugins::run_dir_ready(paths)
                        .map_err(WriteError::Unsupported)?;
                }
                Start::Switch
            }
            Expect::Market(_) => Start::Market(crate::market::manage::precheck(paths, cmd)?),
            _ => Start::Update(Box::new(crate::update::precheck(paths, cmd)?)),
        });
    }
    let (dir, mut manifest) = backup(paths, plan)?;
    let shown_dir = shown(paths, &dir);
    let fail = |manifest: &mut Manifest, code: &'static str, reason: Text, output: String| {
        manifest.status = "failed".into();
        let _ = write_manifest(paths, &dir, manifest);
        log::warn!("外部コマンドでの切り替えに失敗しました({code})");
        WriteError::Cli {
            code,
            reason,
            output: (!output.is_empty()).then_some(output),
            dir: shown_dir.clone(),
        }
    };
    let mut notes: Vec<Text> = Vec::new();
    let mut outcome = None;
    // A marketplace's command showed its operation done: its later checks
    // are not run.
    let mut checks_not_needed = false;
    for ((cmd, spec), start) in plan.commands.iter().zip(&specs).zip(&befores) {
        if checks_not_needed
            && matches!(&cmd.expect, Expect::Market(m) if m.role == MarketRole::Check)
        {
            continue;
        }
        let limits = crate::update::limits_for(cmd, hooks.cli_timeout);
        // A marketplace's command: its own environment, folder and check.
        if let (Expect::Market(m), Start::Market(before)) = (&cmd.expect, start) {
            let env = crate::update::env_for(paths, cmd);
            let out =
                match crate::cli::run_spec(&cmd.program, spec, &cmd.args, &search, &env, limits) {
                    Ok(o) => o,
                    Err(e) => {
                        let reason = crate::market::manage::run_failed(paths, cmd, m, &e);
                        return Err(fail(&mut manifest, e.code(), reason, String::new()));
                    }
                };
            log::info!("{} を実行しました(終了コード {:?})", cmd.program, out.code);
            match crate::market::manage::verify(paths, cmd, m, &out, before) {
                Ok(v) => {
                    for n in v.notes {
                        if !notes.contains(&n) {
                            notes.push(n);
                        }
                    }
                    outcome = v.outcome.or(outcome);
                    checks_not_needed |= v.checks_not_needed;
                }
                Err(e) => {
                    manifest.status = "failed".into();
                    let _ = write_manifest(paths, &dir, &manifest);
                    log::warn!(
                        "外部コマンドでの marketplace の操作に失敗しました({})",
                        e.code()
                    );
                    let summary = output_summary(paths, &format!("{}\n{}", out.stdout, out.stderr));
                    return Err(with_backup(e, &shown_dir, &summary));
                }
            }
            continue;
        }
        let Expect::Switch {
            file: cmd_file,
            key: cmd_key,
            enabled: cmd_enabled,
        } = &cmd.expect
        else {
            // An update: its own environment and folder, its own check.
            let Start::Update(before_update) = start else {
                unreachable!("an update's starting state is checked before the backup");
            };
            let env = crate::update::env_for(paths, cmd);
            let out =
                match crate::cli::run_spec(&cmd.program, spec, &cmd.args, &search, &env, limits) {
                    Ok(o) => o,
                    Err(e) => {
                        // What a stopped command may have left (git: the
                        // working tree partway; acm repairs nothing).
                        let reason = crate::update::run_failed(paths, cmd, &e);
                        return Err(fail(&mut manifest, e.code(), reason, String::new()));
                    }
                };
            log::info!("{} を実行しました(終了コード {:?})", cmd.program, out.code);
            match crate::update::verify(paths, cmd, &out, before_update) {
                Ok(v) => {
                    notes.extend(v.notes);
                    outcome = v.outcome.map(Outcome::from).or(outcome);
                }
                Err(e) => {
                    manifest.status = "failed".into();
                    let _ = write_manifest(paths, &dir, &manifest);
                    log::warn!("外部コマンドでの更新に失敗しました({})", e.code());
                    let summary = output_summary(paths, &format!("{}\n{}", out.stdout, out.stderr));
                    return Err(with_backup(e, &shown_dir, &summary));
                }
            }
            continue;
        };
        let before = plan
            .changes
            .iter()
            .find(|c| normalize(&c.path) == normalize(cmd_file))
            .map(|c| c.before.clone())
            .unwrap_or(Snap::Absent);
        // The CLIs' environment, Claude Code's without telemetry, in the
        // command's folder (acm's own for a switch).
        let run = crate::cli::run_spec(
            &cmd.program,
            spec,
            &cmd.args,
            &search,
            &crate::update::env_for(paths, cmd),
            limits,
        );
        let out = match run {
            Ok(o) => o,
            Err(e) => {
                let code = e.code();
                return Err(fail(&mut manifest, code, e.text(paths), String::new()));
            }
        };
        let summary = output_summary(paths, &format!("{}\n{}", out.stdout, out.stderr));
        log::info!("{} を実行しました(終了コード {:?})", cmd.program, out.code);
        let (prog, file, key) = (&cmd.program, shown(paths, cmd_file), cmd_key.join("."));
        // The settings file: the key at the requested state, nothing else
        // changed.
        let now = snap_of(paths, &fs, cmd_file);
        let (Some(old), Some(new)) = (
            settings_value(&before),
            now.as_ref().ok().and_then(settings_value),
        ) else {
            return Err(fail(
                &mut manifest,
                "cli_failed",
                crate::text!(
                    "{prog} の実行後に {file} を読めませんでした",
                    "Could not read {file} after running {prog}",
                    prog = prog,
                    file = file,
                ),
                summary,
            ));
        };
        let mut at = &new;
        for k in cmd_key {
            at = at.get(k).unwrap_or(&serde_json::Value::Null);
        }
        if at.as_bool() != Some(*cmd_enabled) {
            let reason = match out.code {
                Some(0) => crate::text!(
                    "{prog} を実行しましたが、{file} の {key} が求めた状態になっていません",
                    "Ran {prog}, but {key} in {file} is not in the requested state",
                    prog = prog,
                    file = file,
                    key = key,
                ),
                Some(code) => crate::text!(
                    "{prog} を実行しましたが(終了コード {code})、{file} の {key} が求めた状態になっていません",
                    "Ran {prog} (exit code {code}), but {key} in {file} is not in the requested state",
                    prog = prog,
                    code = code,
                    file = file,
                    key = key,
                ),
                None => crate::text!(
                    "{prog} を実行しましたが(終了コードなし)、{file} の {key} が求めた状態になっていません",
                    "Ran {prog} (no exit code), but {key} in {file} is not in the requested state",
                    prog = prog,
                    file = file,
                    key = key,
                ),
            };
            return Err(fail(&mut manifest, "cli_failed", reason, summary));
        }
        if without(old, cmd_key) != without(new, cmd_key) {
            return Err(fail(
                &mut manifest,
                "cli_unexpected",
                crate::text!(
                    "{prog} の実行で、{file} の {key} 以外の設定も変わりました",
                    "Running {prog} also changed settings in {file} other than {key}",
                    prog = prog,
                    file = file,
                    key = key,
                ),
                summary,
            ));
        }
        // The state as the scan reads it.
        let scan = crate::scan::scan(paths);
        let state = scan
            .assets
            .iter()
            .find(|a| a.id == cmd.asset_id)
            .and_then(|a| a.readers.iter().find(|r| Some(r.harness) == cmd.harness))
            .and_then(|r| r.enabled);
        if state != Some(*cmd_enabled) {
            return Err(fail(
                &mut manifest,
                "cli_failed",
                crate::text!(
                    "{prog} を実行しましたが、一覧での状態が求めた状態になっていません",
                    "Ran {prog}, but the list does not show the requested state",
                    prog = prog,
                ),
                summary,
            ));
        }
        // What the CLI left where it started (a caution, as for an update).
        if in_run_dir(cmd)
            && let Some(n) = crate::update::plugins::run_dir_left(paths)
            && !notes.contains(&n)
        {
            notes.push(n);
        }
    }
    // What the CLIs actually wrote is what acm "left" (for a later restore).
    for e in &mut manifest.entries {
        if let Ok(now) = snap_of(paths, &fs, &e.path) {
            e.after_digest = now.digest();
        }
    }
    manifest.status = "applied".into();
    write_manifest(paths, &dir, &manifest)?;
    // A settings file whose comments the CLI dropped: the result says where
    // the original is too (stage M's decision S4).
    let lost = plan
        .market
        .iter()
        .flat_map(|m| &m.comments_lost)
        .filter(|p| {
            manifest
                .kept
                .iter()
                .any(|k| k.blob.is_some() && normalize(&k.path) == normalize(p))
        });
    for p in lost {
        notes.push(crate::market::manage::words::result::original_kept(
            &shown(paths, p),
            &shown_dir,
        ));
    }
    match plan.kind {
        PlanKind::Update => log::info!("外部コマンドで更新しました({} 件)", plan.commands.len()),
        PlanKind::Market => log::info!(
            "外部コマンドで marketplace を操作しました({} 件)",
            plan.commands.len()
        ),
        _ => log::info!("外部コマンドで切り替えました({} 件)", plan.commands.len()),
    }
    Ok(Applied {
        backup_id: plan.backup_id.clone(),
        backup_dir: dir,
        notes,
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list of backups is sorted by id: within one second the order is
    /// the order of the milliseconds, and the form stays the one older
    /// records have.
    #[test]
    fn backup_ids_of_one_second_sort_by_time() {
        let at = |ms| UNIX_EPOCH + std::time::Duration::from_millis(1_790_000_000_000 + ms);
        let ids: Vec<String> = [0u64, 1, 17, 256, 999, 1000]
            .into_iter()
            .map(|ms| backup_id(at(ms)))
            .collect();
        assert!(ids.iter().all(|i| is_backup_id(i)), "{ids:?}");
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(sorted, ids);
    }

    const DIR: &str = "~/.acm/backups/20261127-101500-1a2b3c";

    fn cli(output: Option<&str>) -> WriteError {
        WriteError::Cli {
            code: "cli_failed",
            reason: crate::text!(
                "claude を実行しましたが、一覧での状態が求めた状態になっていません",
                "Ran claude, but the list does not show the requested state"
            ),
            output: output.map(str::to_string),
            dir: DIR.into(),
        }
    }

    fn rollback() -> WriteError {
        WriteError::RollbackFailed {
            cause: WriteError::Verify("~/a".into()).problem().lines,
            left: vec!["~/a".into(), "~/b".into()],
            dir: DIR.into(),
        }
    }

    /// A command's output reaches the screen with its addresses masked (a
    /// credentialed remote of git, a CLI echoing a source) and the home as
    /// `~` (I-2).
    #[test]
    fn command_output_is_masked_for_the_screen() {
        let paths = Paths::from_home(r"C:\Users\someone");
        let out = "fatal: unable to access 'https://user:TOKEN@host.example/o/r.git/': 403\n\
                   source git@host.example:o/r.git?x=SECRET from C:\\Users\\someone\\x\n\
                   https://host.example/p?token=SECRET#frag";
        let s = output_summary(&paths, out);
        for secret in ["TOKEN", "user:", "SECRET", "frag", "someone"] {
            assert!(!s.contains(secret), "{secret}: {s}");
        }
        assert!(s.contains("https://host.example/o/r.git/"), "{s}");
        assert!(s.contains("~\\x"), "{s}");
        assert!(s.contains("https://host.example/p?…#…"), "{s}");
        // Words without an address are kept as they are.
        assert_eq!(
            output_summary(&paths, "Plugin demo@market updated (1.0 → 1.1)"),
            "Plugin demo@market updated (1.0 → 1.1)"
        );
    }

    /// Each operation's sentence is the Japanese the fragments made before
    /// (`{p} を{what}できませんでした`), byte for byte.
    #[test]
    fn io_sentences_keep_their_japanese() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::from_home(tmp.path());
        let p = tmp.path().join(".claude").join("settings.json");
        for (op, what, en) in [
            (IoOp::Write, "書き込み", "Could not write"),
            (IoOp::Create, "作成", "Could not create"),
            (IoOp::Delete, "削除", "Could not delete"),
            (IoOp::CreateLink, "リンクとして作成", "Could not create"),
            (IoOp::Replace, "置き換え", "Could not replace"),
            (IoOp::Record, "記録", "Could not record"),
            (IoOp::Backup, "バックアップ", "Could not back up"),
        ] {
            let WriteError::Io(t) = io(&paths, &p, op) else {
                panic!("{op:?}");
            };
            assert_eq!(
                t.ja(),
                format!("~/.claude/settings.json を{what}できませんでした")
            );
            assert!(t.en().starts_with(en), "{op:?}: {}", t.en());
            assert!(t.en().contains("~/.claude/settings.json"), "{}", t.en());
        }
    }

    /// The Japanese message of each failure: the wording from before the
    /// English came in, with the end of the last sentence added.
    #[test]
    fn messages_in_japanese() {
        let cases: Vec<(WriteError, String)> = vec![
            (
                WriteError::Denied("~/.claude/.credentials.json".into()),
                "~/.claude/.credentials.json には書き込みません(認証情報の可能性があるため)。"
                    .into(),
            ),
            (
                WriteError::Link(crate::text!(
                    "~/a はリンクのため書き込みません(リンク先を書き換えることになるため)",
                    "acm does not write ~/a because it is a link"
                )),
                "~/a はリンクのため書き込みません(リンク先を書き換えることになるため)。".into(),
            ),
            (
                WriteError::Stale("~/a".into()),
                "~/a が計画の後に変わりました。計画を作り直してください。".into(),
            ),
            (
                WriteError::StaleLaunch("claude".into()),
                "CLI(claude)の起動先が計画の後に変わりました。計画を作り直してください。".into(),
            ),
            (
                WriteError::Parse(
                    "~/a".into(),
                    crate::text!("形式が正しくありません", "it is not valid"),
                ),
                "~/a を読めませんでした(形式が正しくありません)。".into(),
            ),
            (
                WriteError::Unsupported(is_folder("~/a")),
                "~/a はフォルダーです。".into(),
            ),
            (
                WriteError::Io(crate::text!(
                    "~/a を書き込みできませんでした",
                    "Could not write ~/a"
                )),
                "~/a を書き込みできませんでした。".into(),
            ),
            (
                WriteError::Verify("~/a".into()),
                "書いた後の確認で ~/a が計画と違いました。元に戻しました。".into(),
            ),
            (
                WriteError::Backup(crate::text!(
                    "バックアップの置き場所がすでにあります。計画を作り直してください",
                    "The backup folder of this plan already exists. Check again"
                )),
                "バックアップの置き場所がすでにあります。計画を作り直してください。".into(),
            ),
            (
                cli(Some("already in that state")),
                format!(
                    "claude を実行しましたが、一覧での状態が求めた状態になっていません。acm は元に戻していません。書き換える前の設定は {DIR} にあります。CLI の出力: already in that state"
                ),
            ),
            (
                cli(None),
                format!(
                    "claude を実行しましたが、一覧での状態が求めた状態になっていません。acm は元に戻していません。書き換える前の設定は {DIR} にあります。"
                ),
            ),
            (
                WriteError::CliStart {
                    code: "cli_not_found",
                    reason: crate::text!(
                        "CLI が見つかりません: claude",
                        "The CLI was not found: claude"
                    ),
                },
                "CLI が見つかりません: claude。何も実行していません。".into(),
            ),
            (
                rollback(),
                format!(
                    "書き込みに失敗しました。書いた後の確認で ~/a が計画と違いました。一部のパスを元に戻せませんでした(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。元に戻していないパス: ~/a、~/b。書き換える前のファイルは {DIR} にあります。"
                ),
            ),
        ];
        for (e, want) in cases {
            assert_eq!(e.to_string(), want, "{e:?}");
            assert_eq!(e.problem().message().ja(), want);
        }
    }

    /// The parts the screen shows apart: what happened, what acm did, the
    /// paths left, the backup and the CLI's output.
    #[test]
    fn problems_keep_their_parts() {
        let p = cli(Some("out")).problem();
        assert_eq!(p.lines.len(), 1);
        assert!(p.lines[0].ja().ends_with('。'));
        assert_eq!(
            p.state.as_ref().unwrap().en(),
            "acm has not undone anything."
        );
        let b = p.backup.unwrap();
        assert_eq!(b.dir, DIR);
        assert!(b.text.ja().contains(DIR) && b.text.en().contains(DIR));
        assert_eq!(p.cli_output.as_deref(), Some("out"));
        assert!(p.left.is_empty());

        let p = rollback().problem();
        assert_eq!(p.lines[0].en(), "The write failed.");
        assert_eq!(p.lines.len(), 2);
        assert_eq!(p.left, ["~/a", "~/b"]);
        assert_eq!(p.backup.unwrap().dir, DIR);
        assert!(p.state.is_some() && p.cli_output.is_none());
        assert!(!rollback().to_string().contains("元に戻しました"));

        // A stale plan: "make it again" is what to do, not what happened.
        for e in [
            WriteError::Stale("~/a".into()),
            WriteError::StaleLaunch("claude".into()),
        ] {
            assert_eq!(e.code(), "stale");
            let p = e.problem();
            assert_eq!(p.lines.len(), 1);
            assert!(!p.lines[0].ja().contains("作り直して"));
            assert_eq!(p.state.unwrap().en(), "Check again.");
        }
        let p = WriteError::Verify("~/a".into()).problem();
        assert_eq!(p.state.unwrap().ja(), "元に戻しました。");
        let p = WriteError::Denied("~/a".into()).problem();
        assert!(p.state.is_none() && p.backup.is_none());
        assert_eq!(
            p.lines[0].en(),
            "acm does not write ~/a (it may hold credentials)."
        );
    }

    // `manifest.json` as the versions before P5 read it: copies of their
    // definitions, frozen here (the current types would accept what those
    // versions refuse, such as the kind `update`).

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[allow(dead_code)]
    enum OldPlanKind {
        Toggle,
        Restore,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[allow(dead_code)]
    enum OldRole {
        Config,
        File,
        Stash,
        Ledger,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct OldEntry {
        path: PathBuf,
        role: OldRole,
        before: String,
        blob: Option<String>,
        link_target: Option<PathBuf>,
        link_kind: Option<LinkKind>,
        before_digest: String,
        after_digest: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct OldManifest {
        version: u32,
        id: String,
        created_at: String,
        kind: OldPlanKind,
        title: String,
        asset_id: Option<String>,
        status: String,
        entries: Vec<OldEntry>,
        #[serde(default)]
        commands: Vec<String>,
    }

    fn manifest(subject: Option<Subject>) -> Manifest {
        Manifest {
            version: 1,
            id: "20261127-101500-1a2b3c".into(),
            created_at: "2026-11-27T10:15:00Z".into(),
            kind: PlanKind::Toggle,
            title: "「x」を Claude Code で無効にする".into(),
            subject,
            asset_id: None,
            status: "applied".into(),
            entries: Vec::new(),
            commands: Vec::new(),
            kept: Vec::new(),
        }
    }

    /// The kind an update writes is one the versions before P5 read; the
    /// kind it has in memory is not (the frozen copy catches it).
    #[test]
    fn an_update_is_recorded_as_a_switch() {
        assert_eq!(PlanKind::Update.manifest_kind(), PlanKind::Toggle);
        assert_eq!(PlanKind::Restore.manifest_kind(), PlanKind::Restore);
        let mut m = manifest(None);
        m.kind = PlanKind::Update.manifest_kind();
        let text = serde_json::to_string(&m).unwrap();
        assert!(serde_json::from_str::<OldManifest>(&text).is_ok(), "{text}");
        m.kind = PlanKind::Update;
        let text = serde_json::to_string(&m).unwrap();
        assert!(
            serde_json::from_str::<OldManifest>(&text).is_err(),
            "{text}"
        );
    }

    /// The same for a marketplace's command (stage M): `toggle` on disk,
    /// which the versions before P5 read; `market` they would refuse.
    #[test]
    fn a_marketplace_command_is_recorded_as_a_switch() {
        use crate::market::manage::MarketAction;
        use crate::write::subject::MarketSubject;
        assert_eq!(PlanKind::Market.manifest_kind(), PlanKind::Toggle);
        let subject = Subject::Market(MarketSubject {
            harness: HarnessId::Copilot,
            action: MarketAction::Remove,
            name: Some("team-tools".into()),
            source_kind: None,
            source_shown: String::new(),
            readd: None,
            force: false,
            removed: Vec::new(),
        });
        let mut m = manifest(Some(subject.clone()));
        m.kind = PlanKind::Market.manifest_kind();
        m.title = subject.title().ja().to_owned();
        let text = serde_json::to_string(&m).unwrap();
        let old: OldManifest = serde_json::from_str(&text).unwrap();
        assert!(old.entries.is_empty());
        assert_eq!(
            old.title,
            "Copilot から marketplace「team-tools」を削除する"
        );
        assert_eq!(backup_kind(&m), PlanKind::Market);
        m.kind = PlanKind::Market;
        let text = serde_json::to_string(&m).unwrap();
        assert!(
            serde_json::from_str::<OldManifest>(&text).is_err(),
            "{text}"
        );
    }

    #[test]
    fn manifests_stay_compatible() {
        use crate::write::subject::ToggleSubject;
        let subject = Subject::Toggle(ToggleSubject {
            asset_name: "x".into(),
            harnesses: vec![HarnessId::Claude],
            enabled: false,
        });
        // A new manifest reads with the old definition (title kept).
        let new = serde_json::to_string(&manifest(Some(subject.clone()))).unwrap();
        assert!(new.contains("\"subject\""), "{new}");
        let old: OldManifest = serde_json::from_str(&new).unwrap();
        assert_eq!(old.title, "「x」を Claude Code で無効にする");
        // An old manifest (no subject) reads with the new definition.
        let without = serde_json::to_string(&manifest(None)).unwrap();
        assert!(!without.contains("subject"), "{without}");
        let m: Manifest = serde_json::from_str(&without).unwrap();
        assert_eq!(m.subject, None);
        let m: Manifest = serde_json::from_str(&new).unwrap();
        assert_eq!(m.subject, Some(subject));
        // A subject this version does not know does not lose the backup.
        let mut v: serde_json::Value = serde_json::from_str(&new).unwrap();
        for odd in [
            serde_json::json!({"type": "future", "what": 1}),
            serde_json::json!({"type": "toggle"}),
            serde_json::json!(42),
        ] {
            v["subject"] = odd;
            let m: Manifest = serde_json::from_value(v.clone()).unwrap();
            assert_eq!(m.subject, None);
            assert_eq!(backup_title(&m).ja(), "「x」を Claude Code で無効にする");
        }
    }

    #[test]
    fn the_runner_is_shown_apart() {
        let paths = Paths::from_home("C:/Users/someone");
        let spec = crate::cli::LaunchSpec {
            program: "C:/Program Files/nodejs/node.exe".into(),
            args: vec!["C:/Users/someone/stub/claude.js".into()],
            found: "C:/Users/someone/stub/claude.cmd".into(),
        };
        let (resolved, runner) = CliCommand::launch_shown(&paths, &spec);
        assert_eq!(resolved, "~/stub/claude.js");
        assert_eq!(runner.as_deref(), Some("C:/Program Files/nodejs/node.exe"));
        let spec = crate::cli::LaunchSpec {
            program: "C:/tools/copilot.exe".into(),
            args: Vec::new(),
            found: "C:/tools/copilot.exe".into(),
        };
        assert_eq!(
            CliCommand::launch_shown(&paths, &spec),
            ("C:/tools/copilot.exe".to_string(), None)
        );
    }
}
