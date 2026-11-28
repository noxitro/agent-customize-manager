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

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
    /// An external CLI could not be started; nothing was written or run.
    CliStart {
        code: &'static str,
        reason: Text,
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
            WriteError::Cli { code, .. } | WriteError::CliStart { code, .. } => code,
        }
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
            } => Problem {
                lines: vec![reason.as_sentence()],
                state: Some(crate::text!(
                    "acm は元に戻していません。",
                    "acm has not undone anything."
                )),
                backup: Some(BackupAt {
                    dir: dir.clone(),
                    text: crate::text!(
                        "書き換える前の設定は {dir} にあります。",
                        "The settings from before the change are in {dir}.",
                        dir = dir,
                    ),
                }),
                cli_output: output.clone(),
                ..Problem::default()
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
                cli_output: None,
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

/// An external command a plan runs (P4b: plugin switches by the official
/// CLIs). It is started without a shell, each argument as it is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliCommand {
    pub harness: HarnessId,
    /// An allow-listed command name (`claude`, `copilot`).
    pub program: String,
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
    /// The asset whose state the run must leave at `enabled`.
    #[serde(skip)]
    pub asset_id: String,
    #[serde(skip)]
    pub enabled: bool,
    /// The settings file the CLI is expected to change, and the only key
    /// it may change there.
    #[serde(skip)]
    pub file: PathBuf,
    #[serde(skip)]
    pub key: Vec<String>,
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
}

/// Digest over the plan id, every command (its name, what it resolved to
/// and its arguments) and, for every path, its old and new state.
pub fn plan_digest(id: &str, changes: &[Change], commands: &[CliCommand]) -> String {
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
    }
    for c in changes {
        h.update([0u8]);
        h.update(normalize(&c.path).as_bytes());
        h.update([0u8]);
        h.update(c.before.digest().as_bytes());
        h.update([0u8]);
        h.update(c.after.digest().as_bytes());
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

/// `20261115-093000-1a2b` (UTC).
fn backup_id(now: SystemTime) -> String {
    let iso = iso8601(now).unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
    let stamp: String = iso
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect::<String>()
        .replace('T', "-");
    format!("{stamp}-{}", &new_id()[..6])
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
        }
    }

    /// Adds the external commands the plan runs (the digest covers them).
    pub fn with_commands(mut self, commands: Vec<CliCommand>) -> Self {
        self.digest = plan_digest(&self.id, &self.changes, &commands);
        self.commands = commands;
        self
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

/// Creates the folder of `path` when it lies under `~/.acm`; elsewhere the
/// folder must already exist.
fn ensure_parent(paths: &Paths, path: &Path) -> Result<(), WriteError> {
    let Some(parent) = path.parent() else {
        return Err(io(paths, path, IoOp::Write));
    };
    if parent.is_dir() {
        return Ok(());
    }
    let under_state = normalize(parent).starts_with(&normalize(&paths.state_dir()));
    if !under_state {
        return Err(WriteError::Unsupported(crate::text!(
            "{p} のフォルダーがありません",
            "The folder of {p} does not exist",
            p = shown(paths, path),
        )));
    }
    std::fs::create_dir_all(parent).map_err(|_| io(paths, parent, IoOp::Create))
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
) -> Result<(), PutError> {
    let failed = || hooks.fail_put.as_ref().is_some_and(|f| f(path));
    match to {
        Snap::File(bytes) => {
            ensure_parent(paths, path).map_err(untouched)?;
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
            ensure_parent(paths, path).map_err(untouched)?;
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
                let blob = dir.join(&name);
                std::fs::write(&blob, bytes).map_err(|_| io(paths, &blob, IoOp::Backup))?;
                // Read the copy back: a backup that is not there is no backup.
                let back = std::fs::read(&blob).map_err(|_| io(paths, &blob, IoOp::Backup))?;
                if &back != bytes {
                    return Err(WriteError::Backup(crate::text!(
                        "{p} のバックアップが元と一致しません",
                        "The backup of {p} does not match the original",
                        p = shown(paths, &c.path),
                    )));
                }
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
    let m = Manifest {
        version: 1,
        id: plan.backup_id.clone(),
        created_at: plan.created_at.clone(),
        kind: plan.kind,
        title: plan.title.ja().to_owned(),
        subject: plan.subject.clone(),
        asset_id: plan.asset_id.clone(),
        status: "pending".into(),
        entries,
        commands: plan.commands.iter().map(|c| c.program.clone()).collect(),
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
fn broken_record() -> WriteError {
    WriteError::Backup(crate::text!(
        "バックアップの記録が壊れています",
        "The record of the backup is broken"
    ))
}

fn backup_state(paths: &Paths, id: &str, e: &BackupEntry) -> Result<Snap, WriteError> {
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
/// write. Paths that changed since acm wrote them carry a warning.
pub fn plan_restore(paths: &Paths, id: &str) -> Result<Plan, WriteError> {
    let m = read_backup(paths, id).ok_or_else(|| {
        WriteError::Backup(crate::text!(
            "このバックアップは見つかりません",
            "This backup was not found"
        ))
    })?;
    let fs = SafeFs::new(paths);
    let mut changes = Vec::new();
    for e in &m.entries {
        let link_ok = e.before == "link" || e.role == Role::File;
        check_path(paths, &fs, &e.path, link_ok)?;
        let target = backup_state(paths, id, e)?;
        let now = snap_of(paths, &fs, &e.path)?;
        if now.same(&target) {
            continue;
        }
        let warning = (now.digest() != e.after_digest).then(|| {
            crate::text!(
                "acm が書いた後にも変わっています。戻すと、その後の変更も消えます",
                "It has changed since acm wrote it. Restoring it also undoes those later changes"
            )
        });
        changes.push(Change {
            path: e.path.clone(),
            before: now,
            after: target,
            format: format_of(&e.path),
            role: e.role,
            summary: None,
            warning,
        });
    }
    if changes.is_empty() {
        return Err(WriteError::Unsupported(crate::text!(
            "このバックアップの時点と同じ状態のため、戻すものがありません",
            "Everything is as it was at this backup, so there is nothing to restore"
        )));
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
fn restore_effects(paths: &Paths, changes: &[Change]) -> Vec<Effect> {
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
    /// Time limit of external commands (the default is long).
    pub cli_timeout: Option<std::time::Duration>,
}

/// Result of a successful application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub backup_id: String,
    pub backup_dir: PathBuf,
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
    for c in &plan.changes {
        let link_ok = matches!(c.before, Snap::Link { .. }) || matches!(c.after, Snap::Link { .. });
        check_path(paths, &fs, &c.path, link_ok)?;
        ensure_unchanged(paths, &fs, c)?;
    }
    let (dir, mut manifest) = backup(paths, plan)?;

    // Paths acm changed, and whether "absent" is a state acm left there.
    let mut done: Vec<(&Change, bool)> = Vec::new();
    let mut failure: Option<WriteError> = None;
    for c in &plan.changes {
        if let Some(h) = &hooks.before_put {
            h(&c.path);
        }
        match put(paths, &fs, &c.path, Some(&c.before), &c.after, hooks) {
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
            if !ours || put(paths, &fs, &c.path, Some(&now), &c.before, hooks).is_err() {
                left.push(shown(paths, &c.path));
            }
        }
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
    })
}

// ---- external CLIs (P4b) ---------------------------------------------------------

/// The CLI's output for the error message: the end of it, the home shown as
/// `~`, at most a few hundred characters.
fn output_summary(paths: &Paths, out: &str) -> String {
    let home = paths.home().to_string_lossy().into_owned();
    let mut text = out
        .replace(&home, "~")
        .replace(&home.replace('\\', "/"), "~");
    if let Ok(c) = std::fs::canonicalize(paths.home()) {
        let c = crate::scan::util::strip_verbatim(&c.to_string_lossy());
        text = text.replace(&c, "~");
    }
    // JSON output escapes the backslashes of the home too.
    text = text.replace(&home.replace('\\', "\\\\"), "~");
    // A user name in any other path (another profile, a temporary folder).
    let text = crate::scan::util::mask_user_dirs(&text);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(8)..].join(" / ");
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

/// A plan that runs commands writes nothing itself ([`apply_cli`]): each
/// of its changes must be the predicted change of a command's settings
/// file. A plan that also edits other files is refused.
pub fn check_mixed(changes: &[Change], commands: &[CliCommand]) -> Result<(), WriteError> {
    if commands.is_empty() {
        return Ok(());
    }
    let predicted = |c: &Change| {
        c.role == Role::Config
            && commands
                .iter()
                .any(|m| normalize(&m.file) == normalize(&c.path))
    };
    if changes.iter().all(predicted) {
        Ok(())
    } else {
        Err(WriteError::Unsupported(crate::text!(
            "CLI の実行とファイルの書き換えが 1 つの計画に混ざっているため、適用しません",
            "acm does not apply this plan because it mixes running a CLI with rewriting files"
        )))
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

/// Applies a plan of external commands: backs the settings up, runs each
/// command, then checks the result the way the scan reads it. A run that
/// does not reach the requested state, or that changed other keys, fails
/// without putting anything back (the CLI may also have changed state acm
/// does not read); the error says where the backup is.
fn apply_cli(paths: &Paths, plan: &Plan, hooks: &Hooks) -> Result<Applied, WriteError> {
    check_mixed(&plan.changes, &plan.commands)?;
    let fs = SafeFs::new(paths);
    for c in &plan.changes {
        check_path(paths, &fs, &c.path, false)?;
        ensure_unchanged(paths, &fs, c)?;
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
    let limits = crate::cli::RunLimits {
        timeout: hooks
            .cli_timeout
            .unwrap_or(crate::cli::RunLimits::default().timeout),
        ..crate::cli::RunLimits::default()
    };
    for (cmd, spec) in plan.commands.iter().zip(&specs) {
        let before = plan
            .changes
            .iter()
            .find(|c| normalize(&c.path) == normalize(&cmd.file))
            .map(|c| c.before.clone())
            .unwrap_or(Snap::Absent);
        let run = crate::cli::run_spec(
            &cmd.program,
            spec,
            &cmd.args,
            &search,
            &paths.cli_env(),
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
        let (prog, file, key) = (&cmd.program, shown(paths, &cmd.file), cmd.key.join("."));
        // The settings file: the key at the requested state, nothing else
        // changed.
        let now = snap_of(paths, &fs, &cmd.file);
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
        for k in &cmd.key {
            at = at.get(k).unwrap_or(&serde_json::Value::Null);
        }
        if at.as_bool() != Some(cmd.enabled) {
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
        if without(old, &cmd.key) != without(new, &cmd.key) {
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
            .and_then(|a| a.readers.iter().find(|r| r.harness == cmd.harness))
            .and_then(|r| r.enabled);
        if state != Some(cmd.enabled) {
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
    }
    // What the CLIs actually wrote is what acm "left" (for a later restore).
    for e in &mut manifest.entries {
        if let Ok(now) = snap_of(paths, &fs, &e.path) {
            e.after_digest = now.digest();
        }
    }
    manifest.status = "applied".into();
    write_manifest(paths, &dir, &manifest)?;
    log::info!("外部コマンドで切り替えました({} 件)", plan.commands.len());
    Ok(Applied {
        backup_id: plan.backup_id.clone(),
        backup_dir: dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// `manifest.json` as the version before `subject` read it.
    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct OldManifest {
        version: u32,
        id: String,
        created_at: String,
        kind: PlanKind,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        asset_id: Option<String>,
        status: String,
        entries: Vec<BackupEntry>,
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
        }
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
