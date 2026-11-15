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

/// Largest file acm rewrites or backs up.
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// One application at a time in this process.
static APPLY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("{0} には書き込みません(認証情報の可能性があるため)")]
    Denied(String),
    #[error("{0}")]
    Link(String),
    #[error("{0} が計画の後に変わりました。計画を作り直してください")]
    Stale(String),
    #[error("{0} を読めませんでした({1})")]
    Parse(String, String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Io(String),
    #[error("書いた後の確認で {0} が計画と違いました。元に戻しました")]
    Verify(String),
    #[error("{0}")]
    Backup(String),
    /// A write failed and some paths could not be put back.
    #[error(
        "書き込みに失敗し({cause})、次のパスは元に戻していません: {left}(ほかのプログラムが書き換えていたか、読めなかったか、書き戻せなかったため)。書き換える前のファイルは {dir} にあります"
    )]
    RollbackFailed {
        cause: String,
        /// The paths left as they are (`~` form), joined with `、`.
        left: String,
        dir: String,
    },
}

impl WriteError {
    pub fn code(&self) -> &'static str {
        match self {
            WriteError::Denied(_) => "denied",
            WriteError::Link(_) => "link",
            WriteError::Stale(_) => "stale",
            WriteError::Parse(..) => "parse",
            WriteError::Unsupported(_) => "unsupported",
            WriteError::Io(_) => "io",
            WriteError::Verify(_) => "verify_failed",
            WriteError::Backup(_) => "backup_failed",
            WriteError::RollbackFailed { .. } => "rollback_failed",
        }
    }
}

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
    pub summary: Option<String>,
    /// Shown next to the file (a restore that loses a later change).
    pub warning: Option<String>,
}

/// Predicted state of one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub harness: HarnessId,
    pub before: Option<bool>,
    pub after: Option<bool>,
}

/// A harness that the request covered but that is left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub harness: HarnessId,
    pub reason: String,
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
    pub title: String,
    pub asset_id: Option<String>,
    pub enabled: Option<bool>,
    pub changes: Vec<Change>,
    pub effects: Vec<Effect>,
    pub skipped: Vec<Skipped>,
    pub notes: Vec<String>,
    /// Folder name under `~/.acm/backups/` used when it is applied.
    pub backup_id: String,
}

/// Digest over the plan id and, for every path, its old and new state.
pub fn plan_digest(id: &str, changes: &[Change]) -> String {
    let mut h = Sha256::new();
    h.update(id.as_bytes());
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
        title: String,
        asset_id: Option<String>,
        enabled: Option<bool>,
        changes: Vec<Change>,
        effects: Vec<Effect>,
        skipped: Vec<Skipped>,
        notes: Vec<String>,
    ) -> Self {
        let id = new_id();
        let now = SystemTime::now();
        Plan {
            digest: plan_digest(&id, &changes),
            id,
            created_at: iso8601(now).unwrap_or_default(),
            kind,
            title,
            asset_id,
            enabled,
            changes,
            effects,
            skipped,
            notes,
            backup_id: backup_id(now),
        }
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
        return Err(WriteError::Unsupported(format!(
            "{} は絶対パスではありません",
            shown(paths, path)
        )));
    }
    for a in path.ancestors().skip(1) {
        if a.parent().is_none() {
            break;
        }
        if is_link(a) {
            return Err(WriteError::Link(format!(
                "{} はリンクの先にあるため書き込みません(リンク: {})",
                shown(paths, path),
                shown(paths, a)
            )));
        }
    }
    if !link_ok && is_link(path) {
        return Err(WriteError::Link(format!(
            "{} はリンクのため書き込みません(リンク先を書き換えることになるため)",
            shown(paths, path)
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
            return Err(WriteError::Io(format!(
                "{} を確かめられませんでした",
                shown(paths, path)
            )));
        }
    };
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = std::fs::read_link(path).map_err(|_| {
            WriteError::Io(format!(
                "{} のリンク先を読めませんでした",
                shown(paths, path)
            ))
        })?;
        return Ok(Snap::Link {
            target,
            kind: link_kind(path, ft),
        });
    }
    if ft.is_dir() {
        return Err(WriteError::Unsupported(format!(
            "{} はフォルダーです",
            shown(paths, path)
        )));
    }
    match fs.read_all(path, MAX_FILE_BYTES) {
        Ok(b) => Ok(Snap::File(b)),
        Err(ReadError::NotFound) => Ok(Snap::Absent),
        Err(ReadError::Denied) => Err(WriteError::Denied(shown(paths, path))),
        Err(ReadError::TooLarge) => Err(WriteError::Unsupported(format!(
            "{} が大きすぎます",
            shown(paths, path)
        ))),
        Err(ReadError::Io(_)) => Err(WriteError::Io(format!(
            "{} を読めませんでした",
            shown(paths, path)
        ))),
    }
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

fn io(paths: &Paths, p: &Path, what: &str) -> WriteError {
    WriteError::Io(format!("{} を{what}できませんでした", shown(paths, p)))
}

/// Creates the folder of `path` when it lies under `~/.acm`; elsewhere the
/// folder must already exist.
fn ensure_parent(paths: &Paths, path: &Path) -> Result<(), WriteError> {
    let Some(parent) = path.parent() else {
        return Err(io(paths, path, "書き込み"));
    };
    if parent.is_dir() {
        return Ok(());
    }
    let under_state = normalize(parent).starts_with(&normalize(&paths.state_dir()));
    if !under_state {
        return Err(WriteError::Unsupported(format!(
            "{} のフォルダーがありません",
            shown(paths, path)
        )));
    }
    std::fs::create_dir_all(parent).map_err(|_| io(paths, parent, "作成"))
}

fn temp_name(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(
        ".{name}.acm-{}-{}.tmp",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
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
        return Err(WriteError::Unsupported(format!(
            "{} はフォルダーです",
            shown(paths, path)
        )));
    } else {
        std::fs::remove_file(path)
    };
    r.map_err(|_| io(paths, path, "削除"))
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
    r.map_err(|_| io(paths, path, "リンクとして作成"))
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
            let tmp = temp_name(path);
            let written = (|| {
                use std::io::Write;
                let mut f = std::fs::File::create_new(&tmp)?;
                f.write_all(bytes)?;
                f.sync_all()
            })();
            if written.is_err() {
                let _ = std::fs::remove_file(&tmp);
                return Err(untouched(io(paths, path, "書き込み")));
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
                    err: io(paths, path, "置き換え"),
                    touched,
                });
            }
            std::fs::rename(&tmp, path).map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                PutError {
                    err: io(paths, path, "置き換え"),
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
                return Err(removed(io(paths, path, "リンクとして作成")));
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
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    /// `pending` while writing, then `applied` or `rolledBack`.
    pub status: String,
    pub entries: Vec<BackupEntry>,
}

fn write_manifest(paths: &Paths, dir: &Path, m: &Manifest) -> Result<(), WriteError> {
    let text = serde_json::to_vec_pretty(m).map_err(|_| io(paths, dir, "記録"))?;
    std::fs::write(dir.join("manifest.json"), text).map_err(|_| io(paths, dir, "記録"))
}

fn backup(paths: &Paths, plan: &Plan) -> Result<(PathBuf, Manifest), WriteError> {
    let dir = paths.backups_dir().join(&plan.backup_id);
    if dir.exists() {
        return Err(WriteError::Backup(
            "バックアップの置き場所がすでにあります。計画を作り直してください".into(),
        ));
    }
    std::fs::create_dir_all(&dir).map_err(|_| io(paths, &dir, "作成"))?;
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
                std::fs::write(&blob, bytes).map_err(|_| io(paths, &blob, "バックアップ"))?;
                // Read the copy back: a backup that is not there is no backup.
                let back = std::fs::read(&blob).map_err(|_| io(paths, &blob, "バックアップ"))?;
                if &back != bytes {
                    return Err(WriteError::Backup(format!(
                        "{} のバックアップが元と一致しません",
                        shown(paths, &c.path)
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
        title: plan.title.clone(),
        asset_id: plan.asset_id.clone(),
        status: "pending".into(),
        entries,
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

/// One backup by id.
pub fn read_backup(paths: &Paths, id: &str) -> Option<Manifest> {
    if !is_backup_id(id) {
        return None;
    }
    let text = std::fs::read(paths.backups_dir().join(id).join("manifest.json")).ok()?;
    serde_json::from_slice(&text).ok()
}

fn backup_state(paths: &Paths, id: &str, e: &BackupEntry) -> Result<Snap, WriteError> {
    match e.before.as_str() {
        "absent" => Ok(Snap::Absent),
        "file" => {
            let name = e.blob.as_deref().unwrap_or_default();
            if !name.ends_with(".bin") || name.contains(['/', '\\', ':']) || name.contains("..") {
                return Err(WriteError::Backup(
                    "バックアップの記録が壊れています".into(),
                ));
            }
            let blob = paths.backups_dir().join(id).join(name);
            let bytes = std::fs::read(&blob)
                .map_err(|_| WriteError::Backup("バックアップのファイルが見つかりません".into()))?;
            let snap = Snap::File(bytes);
            if snap.digest() != e.before_digest {
                return Err(WriteError::Backup(
                    "バックアップのファイルが記録と一致しません".into(),
                ));
            }
            Ok(snap)
        }
        "link" => match (&e.link_target, e.link_kind) {
            (Some(t), Some(k)) => Ok(Snap::Link {
                target: t.clone(),
                kind: k,
            }),
            _ => Err(WriteError::Backup(
                "バックアップの記録が壊れています".into(),
            )),
        },
        _ => Err(WriteError::Backup(
            "バックアップの記録が壊れています".into(),
        )),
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
    let m = read_backup(paths, id)
        .ok_or_else(|| WriteError::Backup("このバックアップは見つかりません".into()))?;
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
            "acm が書いた後にも変わっています。戻すと、その後の変更も消えます".to_string()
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
        return Err(WriteError::Unsupported(
            "このバックアップの時点と同じ状態のため、戻すものがありません".into(),
        ));
    }
    Ok(Plan::new(
        PlanKind::Restore,
        format!("バックアップから戻す: {}", m.title),
        m.asset_id.clone(),
        None,
        changes,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ))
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
            let cause = match &e {
                WriteError::Verify(p) => format!("書いた後の確認で {p} が計画と違いました"),
                other => other.to_string(),
            };
            WriteError::RollbackFailed {
                cause,
                left: left.join("、"),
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
